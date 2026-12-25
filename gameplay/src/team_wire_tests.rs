//! Two-team wire output is byte-identical to the output before the third
//! team was added (`docs/three-team-design.md`): every team-bearing engine
//! message and its 2.12 transcoding, for the v1.0 retail and prototype
//! profiles and each two-team mode. Synthetic values only.
use crate::protocol::{EndOfGame, GameInfo, ScoreChange, ScoreChangeReason, encode_hex};
use crate::protocol_v212::OptIn;
use crate::protocol_v212::live::{Dialect, LiveConfig};
use crate::replication::{
    self, CharacterCreation, CharacterInfo, MagCharacterInfo, MatchPhase, MatchStateCreation,
    ObjectiveControlDelta, ObjectiveControlSnapshot, ObjectiveSequenceDelta, ObjectiveState,
    ObjectiveStateActor, ObjectiveStateDelta, ObjectiveStateSnapshot, PlayerAndSquad,
    SquadCreation, SquadObjectiveAssignment, TeamSpawnDeadline, TeamVehicleSpawnDeadline,
};
use crate::wire_profile::{WireProfile, WireProfileCatalog};

fn retail() -> WireProfile {
    WireProfileCatalog::embedded().profile(20231).unwrap()
}
fn dialect() -> Dialect {
    Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default())
}

fn info(team: u8, squad_index: u16) -> CharacterInfo {
    CharacterInfo {
        team,
        faction: 2,
        character_class: 21,
        name: "Synthetic".into(),
        client_index: 5,
        squad_index,
        account_id: 0x0102_0304,
        np_identity: [0x5a; 36],
    }
}
fn player_and_squad(team: u8) -> PlayerAndSquad {
    let squad_index = u16::from(team) * 16 + 6;
    PlayerAndSquad {
        sequence: 1,
        timestamp_ms: 4321,
        player: CharacterCreation {
            object_index: 5,
            owner_index: 5,
            info: info(team, squad_index),
            mag_info: MagCharacterInfo {
                nominations: 1,
                level: 12,
                leadership_level: 2,
                skill_specialty: 3,
                head_id: 4,
                voice_id: 5,
            },
            skills: None,
        },
        squad: SquadCreation {
            object_index: squad_index,
            owner_index: 0x105,
            members: [
                5,
                u16::MAX,
                u16::MAX,
                u16::MAX,
                u16::MAX,
                u16::MAX,
                u16::MAX,
                9,
            ],
            leader_index: 5,
        },
    }
}
fn actor(state: ObjectiveState) -> ObjectiveStateActor {
    ObjectiveStateActor {
        state,
        change_time_ms: 0x0bad_cafe,
        actor_index: 7,
    }
}
fn control() -> ObjectiveControlSnapshot {
    ObjectiveControlSnapshot {
        sequence: 9,
        timestamp_ms: 777,
        objectives: vec![
            ObjectiveControlDelta {
                object_index: 0,
                state_actor: actor(ObjectiveState::Activated),
                expiration_time_ms: 1000,
                deactivation_time_ms: 2000,
                health_percent: 100,
            },
            ObjectiveControlDelta {
                object_index: 1,
                state_actor: actor(ObjectiveState::Locked),
                expiration_time_ms: 0,
                deactivation_time_ms: 0,
                health_percent: 40,
            },
            ObjectiveControlDelta {
                object_index: 3,
                state_actor: actor(ObjectiveState::Completed),
                expiration_time_ms: 5,
                deactivation_time_ms: 6,
                health_percent: 0,
            },
        ],
    }
}

/// Every two-team team-bearing encoding, by name, as hex.
fn two_team_encodings() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut push = |name: String, bytes: Vec<u8>| out.push((name, encode_hex(&bytes)));
    for (label, profile) in [
        ("prototype", WireProfile::prototype()),
        ("retail", retail()),
    ] {
        // GameInfo for Sabotage, Acquisition, Domination and Suppression.
        for game_type in 0..=3 {
            let info = GameInfo {
                client_index: 3,
                level_name: "synthetic_level".into(),
                start_time_ms: 1234,
                attacking_faction: 1,
                defending_faction: 2,
                maximum_points: [800, 1000],
                current_points: [750, 990],
                game_type,
            };
            push(
                format!("{label}/game_info/{game_type}"),
                info.encode_with_profile(profile).unwrap(),
            );
        }
        for team in 0..=1 {
            push(
                format!("{label}/score_change/{team}"),
                ScoreChange {
                    team,
                    points: -12,
                    reason: ScoreChangeReason::TimedBleed,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
            for major_victory in [false, true] {
                push(
                    format!("{label}/end_of_game/{team}/{major_victory}"),
                    EndOfGame {
                        winning_team: team,
                        major_victory,
                        end_time_ms: 0x0102_0304,
                    }
                    .encode_with_profile(profile)
                    .unwrap(),
                );
            }
            let snapshot = player_and_squad(team);
            push(
                format!("{label}/player_and_squad/{team}"),
                snapshot.encode_with_profile(profile).unwrap(),
            );
            push(
                format!("{label}/player_squad_state/{team}"),
                snapshot
                    .encode_with_match_state_inventory_and_squads_with_profile(
                        &MatchStateCreation {
                            object_index: 0,
                            owner_index: 0x105,
                            phase: MatchPhase::Playing,
                        },
                        None,
                        std::slice::from_ref(&snapshot.squad),
                        profile,
                    )
                    .unwrap(),
            );
            push(
                format!("{label}/squad_assignment/{team}"),
                replication::multiplayer::CharacterSquadAssignment {
                    sequence: 4,
                    timestamp_ms: 99,
                    player: 5,
                    info: &snapshot.player.info,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
            push(
                format!("{label}/spawn_deadline/{team}"),
                TeamSpawnDeadline {
                    sequence: 3,
                    timestamp_ms: 55,
                    object_index: 0,
                    team,
                    deadline_ms: 60_000,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
            push(
                format!("{label}/vehicle_deadline/{team}"),
                TeamVehicleSpawnDeadline {
                    timestamp_ms: 55,
                    object_index: 0,
                    team,
                    deadline_ms: 90_000,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
            push(
                format!("{label}/squad_objective/{team}"),
                SquadObjectiveAssignment {
                    sequence: 8,
                    timestamp_ms: 12,
                    squad_index: u16::from(team) * 16 + 15,
                    objective_index: 3,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
            push(
                format!("{label}/squad_roster/{team}"),
                replication::multiplayer::SquadRoster {
                    sequence: 8,
                    timestamp_ms: 12,
                    squad: u16::from(team) * 16 + 1,
                    members: [5, 6, u16::MAX, u16::MAX, u16::MAX, u16::MAX, u16::MAX, 7],
                    leader: 6,
                }
                .encode_with_profile(profile)
                .unwrap(),
            );
        }
        push(
            format!("{label}/match_phase"),
            replication::multiplayer::MatchPhaseUpdate {
                sequence: 6,
                timestamp_ms: 66,
                phase: MatchPhase::EndCountdown,
            }
            .encode_with_profile(profile)
            .unwrap(),
        );
        push(
            format!("{label}/objective_control"),
            control().encode_with_profile(profile).unwrap(),
        );
        push(
            format!("{label}/objective_control_sequences"),
            control()
                .encode_with_sequences_with_profile(
                    &[ObjectiveSequenceDelta {
                        object_index: 1,
                        sequence_index: 2,
                        start_time_ms: 3,
                    }],
                    profile,
                )
                .unwrap(),
        );
        for (index, batch) in control()
            .encode_bootstrap_batches(profile)
            .unwrap()
            .into_iter()
            .enumerate()
        {
            push(format!("{label}/objective_bootstrap/{index}"), batch);
        }
        push(
            format!("{label}/objective_state"),
            ObjectiveStateSnapshot {
                sequence: 4,
                timestamp_ms: 44,
                objectives: vec![
                    ObjectiveStateDelta {
                        object_index: 2,
                        state_actor: actor(ObjectiveState::Deactivating),
                    },
                    ObjectiveStateDelta {
                        object_index: 4,
                        state_actor: actor(ObjectiveState::Retaking),
                    },
                ],
            }
            .encode_with_profile(profile)
            .unwrap(),
        );
    }
    // The 2.12 transcoder over the retail encodings: plain, and with the
    // objective owners a Sabotage and an Acquisition world record.
    let plain = dialect();
    let sabotage = dialect().with_objective_owners([(0, 1), (1, 1), (3, 0), (4, 1)]);
    let acquisition = dialect()
        .with_objective_owners([(0, 1), (1, 1)])
        .with_acquisition_objectives([(3, 1, false), (4, 1, true)]);
    let engine: Vec<(String, String)> = out
        .iter()
        .filter(|(name, _)| name.starts_with("retail/"))
        .cloned()
        .collect();
    for (label, dialect) in [
        ("plain", plain),
        ("sabotage", sabotage),
        ("acquisition", acquisition),
    ] {
        for (name, hex) in &engine {
            let transcoded = dialect.outbound(&crate::protocol::decode_hex(hex));
            assert!(
                transcoded.notes.is_empty(),
                "{name}: {:?}",
                transcoded.notes
            );
            for (part, message) in transcoded.messages.into_iter().enumerate() {
                out.push((
                    format!("v212/{label}/{}/{part}", &name["retail/".len()..]),
                    encode_hex(&message),
                ));
            }
        }
    }
    out
}

#[test]
fn two_team_wire_output_is_byte_identical() {
    let now = two_team_encodings();
    assert_eq!(now.len(), TWO_TEAM_GOLDEN.len());
    for ((name, hex), (golden_name, golden_hex)) in now.iter().zip(TWO_TEAM_GOLDEN) {
        assert_eq!(name, golden_name);
        assert_eq!(hex, golden_hex, "{name}");
    }
}

// --- Three teams (Escalation): the internal format and its transcoding. ---

use crate::protocol::{GameInfoThirdTeam, StatUpdate, StatValue};
use crate::protocol_v212::first_match;
use crate::protocol_v212::live_objects::{self, BitIn, IndexMap};
use crate::replication::{NO_TEAM, ObjectiveTeams};
use crate::teams::TeamCount;

fn three() -> WireProfile {
    retail().with_team_count(TeamCount::THREE).unwrap()
}
fn three_dialect() -> Dialect {
    dialect().with_team_count(TeamCount::THREE)
}
fn three_map() -> IndexMap {
    IndexMap::default().with_team_count(TeamCount::THREE)
}
/// Reads past a 2.12 ObjectUpdate header.
fn skip_header(bits: &mut BitIn<'_>) {
    for width in [16, 32, 32, 16, live_objects::V212_TYPE_BITS, 32] {
        bits.read(width).unwrap();
    }
}
fn only(out: crate::protocol_v212::live::Outbound) -> Vec<Vec<u8>> {
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    out.messages
}

#[test]
fn team_two_rides_score_change_and_end_of_game_in_two_bits() {
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    for team in 0..=2 {
        let score = ScoreChange {
            team,
            points: 640,
            reason: ScoreChangeReason::TimedBleed,
        };
        let v212 = only(three_dialect().outbound(&score.encode_with_profile(three()).unwrap()));
        let expected = first_match::ScoreChange {
            team,
            points: 640,
            reason: ScoreChangeReason::TimedBleed,
        }
        .encode(opt_in)
        .unwrap();
        assert_eq!(v212, std::slice::from_ref(&expected), "team {team}");
        if team < 2 {
            // The same 2.12 bytes as a two-team world's widened team.
            let two = only(dialect().outbound(&score.encode_with_profile(retail()).unwrap()));
            assert_eq!(two, [expected]);
        }
        let end = EndOfGame {
            winning_team: team,
            major_victory: true,
            end_time_ms: 99,
        };
        let v212 = only(three_dialect().outbound(&end.encode_with_profile(three()).unwrap()));
        assert_eq!(
            v212,
            [first_match::EndOfGame {
                winning_team: team,
                major_victory: true,
                end_time_ms: 99,
            }
            .encode(opt_in)
            .unwrap()]
        );
    }
    // Team 3 is no team; a two-team world still has no team 2.
    let bad = ScoreChange {
        team: 3,
        points: 0,
        reason: ScoreChangeReason::Initial,
    };
    assert_eq!(bad.encode_with_profile(three()), Err("invalid_score_team"));
    let end = |winning_team| EndOfGame {
        winning_team,
        major_victory: false,
        end_time_ms: 0,
    };
    assert_eq!(
        end(3).encode_with_profile(three()),
        Err("invalid_winning_team")
    );
    assert_eq!(
        end(2).encode_with_profile(retail()),
        Err("invalid_winning_team")
    );
}

#[test]
fn a_team_two_character_and_its_squad_transcode_by_copying() {
    // Team 2's squads are 32..48: platoon 8 holds 32..36.
    let mut snapshot = player_and_squad(0);
    snapshot.player.info = info(2, 38);
    snapshot.squad.object_index = 38;
    let state = MatchStateCreation {
        object_index: 0,
        owner_index: 0x105,
        phase: MatchPhase::Playing,
    };
    let encode = |profile| {
        snapshot.encode_with_match_state_inventory_and_squads_with_profile(
            &state,
            None,
            std::slice::from_ref(&snapshot.squad),
            profile,
        )
    };
    // A two-team world has no squad 38 and no team 2.
    assert_eq!(encode(retail()), Err("invalid_squad_index"));
    let v1 = encode(three()).unwrap();
    let done = live_objects::to_v212(&v1, 1, u32::MAX, &three_map());
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    // The client's update back is the engine's exactly (team 2, squad 38).
    assert_eq!(
        live_objects::to_v1(&done.bytes, 1, &three_map())
            .unwrap()
            .bytes,
        v1
    );
    // Character 5's CharacterInfo: team 2 in two bits, then faction 2.
    let mut bits = BitIn::new(&done.bytes);
    skip_header(&mut bits);
    assert_eq!(bits.read(1 + 16).unwrap(), 0x1_0005);
    assert_eq!(bits.read(2).unwrap(), 0b11); // field 0, active
    assert_eq!(bits.read(1 + 16).unwrap(), 0x1_0005); // field 1, owner 5
    assert_eq!(bits.read(1).unwrap(), 0); // field 2
    assert_eq!(bits.read(1).unwrap(), 1); // field 3, CharacterInfo
    assert_eq!(bits.read(2).unwrap(), 2);
    assert_eq!(bits.read(8).unwrap(), 2);
    // Teams 0 and 1 give the 2.12 bytes a two-team world gives.
    for team in 0..=1 {
        let snapshot = player_and_squad(team);
        let two = snapshot.encode_with_profile(retail()).unwrap();
        let three_teams = snapshot.encode_with_profile(three()).unwrap();
        assert_ne!(two, three_teams);
        assert_eq!(
            live_objects::to_v212(&three_teams, 1, u32::MAX, &three_map()).bytes,
            live_objects::to_v212(&two, 1, u32::MAX, &IndexMap::default()).bytes,
        );
    }
    // A squad change into team 2's squads, and team 2's squad orders.
    let assignment = replication::multiplayer::CharacterSquadAssignment {
        sequence: 4,
        timestamp_ms: 99,
        player: 5,
        info: &snapshot.player.info,
    };
    assert!(assignment.encode_with_profile(retail()).is_err());
    let wire = assignment.encode_with_profile(three()).unwrap();
    assert!(
        live_objects::to_v212(&wire, 1, u32::MAX, &three_map())
            .notes
            .is_empty()
    );
    for squad_index in [32, 47] {
        let order = SquadObjectiveAssignment {
            sequence: 8,
            timestamp_ms: 12,
            squad_index,
            objective_index: 3,
        };
        assert_eq!(
            order.encode_with_profile(retail()),
            Err("invalid_squad_index")
        );
        assert!(order.encode_with_profile(three()).is_ok());
    }
    let beyond = SquadObjectiveAssignment {
        sequence: 8,
        timestamp_ms: 12,
        squad_index: 48,
        objective_index: 3,
    };
    assert_eq!(
        beyond.encode_with_profile(three()),
        Err("invalid_squad_index")
    );
}

#[test]
fn the_game_state_carries_team_two_deadlines_at_nine_and_ten() {
    let map = three_map();
    let mut fields = live_objects::GameStateFields::default();
    for (team, deadline) in [(0u8, 10_000u32), (1, 20_000), (2, 30_000)] {
        let player = TeamSpawnDeadline {
            sequence: 3,
            timestamp_ms: 55,
            object_index: 0,
            team,
            deadline_ms: deadline,
        }
        .encode_with_profile(three())
        .unwrap();
        let vehicle = TeamVehicleSpawnDeadline {
            timestamp_ms: 55,
            object_index: 0,
            team,
            deadline_ms: deadline + 1,
        }
        .encode_with_profile(three())
        .unwrap();
        for update in [&player, &vehicle] {
            let done = live_objects::to_v212(update, 1, u32::MAX, &map);
            assert!(done.notes.is_empty(), "{:?}", done.notes);
            assert_eq!(
                live_objects::to_v1(&done.bytes, 1, &map).unwrap().bytes,
                *update
            );
            assert!(fields.observe(update, 1, &map));
        }
        if team < 2 {
            // The 2.12 bytes a two-team world sends for the same deadline.
            let two = TeamSpawnDeadline {
                sequence: 3,
                timestamp_ms: 55,
                object_index: 0,
                team,
                deadline_ms: deadline,
            }
            .encode_with_profile(retail())
            .unwrap();
            assert_eq!(
                live_objects::to_v212(&player, 1, u32::MAX, &map).bytes,
                live_objects::to_v212(&two, 1, u32::MAX, &IndexMap::default()).bytes
            );
        }
    }
    let values: Vec<_> = (5..=10).map(|field| fields.values[field]).collect();
    assert_eq!(
        values,
        [10_000u32, 10_001, 20_000, 20_001, 30_000, 30_001].map(|v| Some(u128::from(v)))
    );
    // The flags byte stays at 11; a two-team world has no team 2.
    assert_eq!(fields.values[11], None);
    assert_eq!(
        TeamSpawnDeadline {
            sequence: 3,
            timestamp_ms: 55,
            object_index: 0,
            team: 2,
            deadline_ms: 1,
        }
        .encode_with_profile(retail())
        .unwrap_err(),
        "invalid_team_spawn_deadline"
    );
    // The match state and phase updates carry all twelve fields.
    let phase = replication::multiplayer::MatchPhaseUpdate {
        sequence: 6,
        timestamp_ms: 66,
        phase: MatchPhase::PostGame,
    }
    .encode_with_profile(three())
    .unwrap();
    assert!(fields.observe(&phase, 1, &map));
    assert_eq!(fields.values[4], Some(MatchPhase::PostGame as u128));
    // GameState CorrectionAck fields keep their 2.12 numbers.
    let ack = |field| {
        let mut ack = vec![0x00, 0x09, 1];
        ack.extend([0, 0, 0, 1, 0, 0, 0, 0, 7, 0, 0, field]);
        ack
    };
    assert_eq!(
        three_dialect().outbound(&ack(9)).messages,
        [{
            let mut v212 = ack(9);
            v212[11] = 8;
            v212
        }]
    );
    assert_eq!(dialect().outbound(&ack(9)).messages[0][14], 11);
}

#[test]
fn the_state_actor_copies_the_escalation_owner_and_controller() {
    let state = |state, actor_index| ObjectiveStateActor {
        state,
        change_time_ms: 9,
        actor_index,
    };
    let snapshot = ObjectiveStateSnapshot {
        sequence: 4,
        timestamp_ms: 40,
        objectives: vec![
            ObjectiveStateDelta {
                object_index: 1,
                state_actor: state(ObjectiveState::Neutral, 0xffff),
            },
            ObjectiveStateDelta {
                object_index: 2,
                // Team 2 capturing team 0's point: the capturer is the actor.
                state_actor: state(ObjectiveState::Activated, 12),
            },
            ObjectiveStateDelta {
                object_index: 3,
                state_actor: state(ObjectiveState::Locked, 0xffff),
            },
        ],
    };
    let teams = [(
        2,
        ObjectiveTeams {
            owner: 0,
            controller: 2,
        },
    )];
    let v1 = snapshot
        .encode_with_teams_with_profile(&[], &teams, three())
        .unwrap();
    // Even with an owner the catalog names, the engine's teams win.
    let map = three_map().with_objective_owners([(1, 1), (2, 1), (3, 1)]);
    let done = live_objects::to_v212(&v1, 1, u32::MAX, &map);
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let mut bits = BitIn::new(&done.bytes);
    skip_header(&mut bits);
    for (index, expected) in [
        (1, (13, 0xffff, [NO_TEAM, NO_TEAM])),
        (2, (3, 12, [0, 2])),
        (3, (9, 0xffff, [NO_TEAM, NO_TEAM])),
    ] {
        assert_eq!(bits.read(1 + 16).unwrap(), 0x1_0000 | index);
        // Fields 0 and 1 unchanged, field 2 the StateActor, then 8 unchanged.
        assert_eq!(bits.read(3).unwrap(), 0b001);
        let found = (
            bits.read(8).unwrap(),
            {
                bits.read(32).unwrap();
                bits.read(16).unwrap()
            },
            [bits.read(8).unwrap() as u8, bits.read(8).unwrap() as u8],
        );
        assert_eq!(found, expected, "objective {index}");
        assert_eq!(bits.read(8).unwrap(), 0);
    }
    assert_eq!(live_objects::to_v1(&done.bytes, 1, &map).unwrap().bytes, v1);
    // The control rows and their bootstrap pages carry the same members.
    let control = ObjectiveControlSnapshot {
        sequence: 9,
        timestamp_ms: 777,
        objectives: (0..100)
            .map(|object_index| ObjectiveControlDelta {
                object_index,
                state_actor: state(ObjectiveState::Deactivated, 0xffff),
                expiration_time_ms: 0,
                deactivation_time_ms: 0,
                health_percent: 100,
            })
            .collect(),
    };
    let owned = [(
        7,
        ObjectiveTeams {
            owner: 2,
            controller: 2,
        },
    )];
    let pages = control
        .encode_bootstrap_batches_with_teams(&owned, three())
        .unwrap();
    assert!(pages.len() > 1);
    for page in &pages {
        assert!(page.len() <= replication::MAX_UPDATE_BYTES);
        let done = live_objects::to_v212(page, 1, u32::MAX, &three_map());
        assert!(done.notes.is_empty(), "{:?}", done.notes);
    }
    let live = ObjectiveControlSnapshot {
        objectives: control.objectives[..40].to_vec(),
        ..control.clone()
    }
    .encode_with_teams_with_profile(&[], &owned, three())
    .unwrap();
    assert!(
        live_objects::to_v212(&live, 1, u32::MAX, &three_map())
            .notes
            .is_empty()
    );
    // Teams are three-team only, unique, ascending and in range.
    assert_eq!(
        control.encode_with_teams_with_profile(&[], &owned, retail()),
        Err("objective_teams_need_three_teams")
    );
    let bad = ObjectiveTeams {
        owner: 3,
        controller: NO_TEAM,
    };
    assert_eq!(
        control.encode_with_teams_with_profile(&[], &[(1, bad)], three()),
        Err("invalid_objective_teams")
    );
    assert_eq!(
        control.encode_with_teams_with_profile(&[], &[owned[0], owned[0]], three()),
        Err("invalid_objective_teams")
    );
}

#[test]
fn a_three_team_game_info_names_every_slot_its_faction() {
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    // Slots play factions 2, 0 and 1 (slot is not faction); the map's owner
    // faction 1 plays slot 2, the role team.
    let info = GameInfo {
        client_index: 7,
        level_name: "synthetic_escalation".into(),
        start_time_ms: 5000,
        attacking_faction: 2,
        defending_faction: 0,
        maximum_points: [800, 800],
        current_points: [785, 800],
        game_type: crate::teams::ESCALATION_GAME_TYPE,
    };
    let third = GameInfoThirdTeam {
        faction: 1,
        role_team: 2,
        maximum_points: 800,
        current_points: 770,
    };
    let v1 = info.encode_with_third_team(three(), Some(third)).unwrap();
    assert_eq!(
        v1.len(),
        info.encode_with_profile(retail()).unwrap().len() + GameInfoThirdTeam::WIRE_BYTES
    );
    let messages = only(three_dialect().outbound(&v1));
    assert_eq!(messages.len(), 3);
    assert_eq!(
        first_match::GameInfo::decode(opt_in, &messages[0]).unwrap(),
        first_match::GameInfo {
            level_name: "synthetic_escalation".into(),
            match_start_time_ms: 5000,
            unknown_global: 0,
            team_factions: [2, 0, 1],
            role_team: 2,
            maximum_points: [800, 800, 800],
            current_points: [785, 800, 770],
            // Internal Escalation (4) is 2.12 GameType_96_Sabotage (1).
            game_type: 1,
            unknown_flag: 0,
        }
    );
    assert_eq!(messages[1], [0x00, 0x05, 0x00, 0x07]);
    // The trailer and the team count must agree on both sides.
    assert_eq!(
        info.encode_with_profile(three()),
        Err("game_info_team_count_mismatch")
    );
    assert_eq!(
        info.encode_with_third_team(retail(), Some(third)),
        Err("game_info_team_count_mismatch")
    );
    assert_eq!(dialect().outbound(&v1).notes, ["invalid_v1_game_info"]);
    let two = GameInfo {
        game_type: 0,
        ..info.clone()
    }
    .encode_with_profile(retail())
    .unwrap();
    assert_eq!(
        three_dialect().outbound(&two).notes,
        ["invalid_v1_game_info"]
    );
    // Two slots of one faction are no three-team GameInfo.
    let twice = GameInfoThirdTeam {
        faction: 2,
        ..third
    };
    assert_eq!(
        three_dialect()
            .outbound(&info.encode_with_third_team(three(), Some(twice)).unwrap())
            .notes,
        ["invalid_three_team_game_info"]
    );
    // A game type with no 2.12 mode is refused, not passed through.
    let unknown = GameInfo {
        game_type: 9,
        ..info
    };
    assert_eq!(
        three_dialect()
            .outbound(
                &unknown
                    .encode_with_third_team(three(), Some(third))
                    .unwrap()
            )
            .notes,
        ["v212_game_type_without_212"]
    );
}

#[test]
fn escalation_statistics_keep_their_212_numbers() {
    assert_eq!(
        first_match::ESCALATION_STATS.map(|(id, _)| id),
        [0x84, 0x85, 0x86, 0x87, 0x88, 0x89]
    );
    for (id, _) in first_match::ESCALATION_STATS {
        assert_eq!(crate::protocol_v212::live::stat_to_v212(id), Some(id));
    }
    // Their neighbours still have no 2.12 number.
    for id in [0x79, 0x83, 0x8a, 0xff] {
        assert_eq!(crate::protocol_v212::live::stat_to_v212(id), None);
    }
    let update = StatUpdate {
        character_index: 4,
        stats: vec![
            StatValue { stat: 2, value: 30 },
            StatValue {
                stat: first_match::ESCALATION_QUICK_VICTORY,
                value: 1,
            },
        ],
    }
    .encode_with_profile(three())
    .unwrap();
    let out = only(three_dialect().outbound(&update));
    let stats = first_match::CharacterStats::decode(OptIn::from_value(Some("1")).unwrap(), &out[0])
        .unwrap();
    assert!(stats.stats.contains(&StatValue {
        stat: first_match::ESCALATION_QUICK_VICTORY,
        value: 1
    }));
}

#[test]
fn a_ladder_climb_reaches_the_engine_and_its_peers_with_its_ladder() {
    // 2.12 climbs ladders client-side: Character state 12 (kPlayerStateLadder)
    // with the ladder named in the state's user-data bytes, no ladder message.
    const LADDER: u64 = 12;
    let mut b = live_objects::BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(41, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 3, live_objects::V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(5, 16).unwrap();
    for field in 0..23 {
        match field {
            4 => {
                b.write(1, 1).unwrap();
                b.write(LADDER, 8).unwrap();
                for byte in [0x2a, 0x01, 0x07] {
                    b.write(byte, 8).unwrap();
                }
            }
            5 => {
                // A vertical move up the ladder: only y changes.
                b.write(1, 1).unwrap();
                b.write(100 * 32, 16).unwrap();
                b.write(0, 1).unwrap();
                b.write(9 * 32, 16).unwrap();
                b.write(100 * 32, 16).unwrap();
            }
            _ => b.write(0, 1).unwrap(),
        }
    }
    b.write(0, 1).unwrap();
    let client = b.finish();
    for (map, profile) in [(IndexMap::default(), retail()), (three_map(), three())] {
        let done = live_objects::to_v1(&client, 1, &map).unwrap();
        assert!(done.notes.is_empty(), "{:?}", done.notes);
        let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, profile).unwrap();
        let fields = crate::player_tracking::ClientCharacterFields::decode_for_owner_with_profile(
            &update, 5, profile,
        )
        .unwrap();
        let state = fields.state.unwrap();
        assert_eq!(
            (state.state, state.stance, state.user_data),
            (12, 0, [0x2a, 0x01, 0x07])
        );
        assert_eq!(fields.position.unwrap().y, 9.);
        // The engine relays it to its peers, and they get the same bytes.
        let relayed = replication::multiplayer::CharacterOwnerDelta {
            sequence: 7,
            timestamp_ms: 500,
            player: 5,
            fields: &fields,
        }
        .encode_with_profile(profile)
        .unwrap();
        let v212 = live_objects::to_v212(&relayed, 1, u32::MAX, &map);
        assert!(v212.notes.is_empty(), "{:?}", v212.notes);
        let mut bits = BitIn::new(&v212.bytes);
        skip_header(&mut bits);
        assert_eq!(bits.read(1 + 16).unwrap(), 0x1_0005);
        assert_eq!(bits.read(4).unwrap(), 0);
        assert_eq!(bits.read(1).unwrap(), 1);
        assert_eq!(bits.read(32).unwrap(), 0x0c2a_0107);
    }
}

/// A synthetic three-team world: slots 0, 1 and 2 play factions 2, 0 and 1;
/// the map's owner (home) faction 1 is slot 2.
struct EscalationWorld {
    dir: std::path::PathBuf,
}
impl EscalationWorld {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mag-synthetic-three-team-wire-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        Self { dir }
    }
    fn write(&self, name: &str, value: serde_json::Value) -> std::path::PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        path
    }
    fn engine(&self) -> crate::Engine<Vec<u8>> {
        use serde_json::json;
        let location =
            json!([{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}]);
        let two = self.write("two.json", json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC two teams",
            "active":{"map_name":"synthetic_home_1","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":0,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,
                "attacking_faction":0,"has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_home_1","owner_faction":1,"spawn_count":1,"locations":location,
                "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                {"index":16,"team":1,"platoon":0,"squad":0,"faction":1,"available":[0],"default_spawn":0}]}]
        }));
        let factions = [2, 0, 1];
        let squads: Vec<_> = (0..3_usize)
            .flat_map(|side| (0..4_usize).map(move |k| (side, k)))
            .map(|(side, k)| {
                json!({"index":side * 16 + k,"team":side,"platoon":0,"squad":k,
                "faction":factions[side],"available":[0],"default_spawn":0})
            })
            .collect();
        let escalation = self.write("escalation.json", json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation",
            "active":{"map_name":"synthetic_escalation","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":32,"squad_capacity":8,
                "factions":factions,"spawn_wave_ms":[20000,20000,20000],
                "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":[800,800,800],
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":"synthetic_escalation","owner_faction":1,"spawn_count":1,
                "locations":location,"squads":squads}]
        }));
        let registry = crate::match_profiles::Registry::load(self.write(
            "profiles.json",
            json!({"format":"mag_match_profiles_v1","profiles":[
                {"profile_id":"escalation-synthetic","spawn_catalog":escalation},
                {"profile_id":"sabotage","spawn_catalog":two.clone()}
            ]}),
        ))
        .unwrap();
        let resources = crate::EngineResources::for_application(
            crate::resources::tests::retail_items(),
            crate::spawn_catalog::SpawnCatalog::load(two).unwrap(),
            None,
            crate::resources::tests::wire_profiles(),
            20231,
        )
        .unwrap();
        crate::Engine::from_resources(Vec::new(), 1_000_000, resources)
            .with_match_profiles(registry)
            .unwrap()
    }
}
impl Drop for EscalationWorld {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_three_team_world_claims_with_every_slot_and_the_home_role() {
    use crate::{BRIDGE_VERSION, Request};
    use std::time::Duration;
    let world = EscalationWorld::new();
    let mut engine = world.engine();
    let opt_in = OptIn::from_value(Some("1")).unwrap();
    engine.enable_protocol_1793(opt_in, LiveConfig::default());
    let ok = |response: crate::Response| {
        assert!(response.ok, "{:?}", response.error);
        response
    };
    ok(engine.handle(
        Request::SelectMatchProfile {
            v: BRIDGE_VERSION,
            request_id: "select".into(),
            formation_id: "formation-escalation".into(),
            profile_id: "escalation-synthetic".into(),
        },
        Duration::ZERO,
        1,
    ));
    ok(engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "configure".into(),
            minimum_players: 3,
            minimum_players_per_team: [1, 1, 1].into(),
            maximum_players: 32,
            application_id: 20231,
            protocol: Some(1793),
        },
        Duration::ZERO,
        1,
    ));
    // Configuration gives the engine and the transcoder the third team.
    assert_eq!(engine.wire_profile.team_count(), TeamCount::THREE);
    assert_eq!(engine.v212.unwrap().team_count(), TeamCount::THREE);
    ok(engine.handle(
        Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: "reserve".into(),
            reservation_id: "synthetic-reservation-0000".into(),
            world_id: 1,
            player_id: 0,
            account_id: 3,
            session_key: "aaaaaaaaaaaaaaaa".into(),
            access_key: "bbbbbbbbbbbbbbbb".into(),
            character: serde_json::from_value(serde_json::json!({"name":"Synthetic Player",
                "faction":1,"head":0,"voice":0,"universe_id":26}))
            .unwrap(),
        },
        Duration::ZERO,
        1,
    ));
    let mut event = |payload: &[u8]| {
        ok(engine.handle(
            Request::Event {
                v: BRIDGE_VERSION,
                request_id: "event".into(),
                reservation_id: "synthetic-reservation-0000".into(),
                world_id: 1,
                player_id: 0,
                transport: crate::Transport::Tcp,
                direction: crate::Direction::ClientToServer,
                rt_type: 0x3d,
                plugin_id: Some(1),
                payload_hex: encode_hex(payload),
            },
            Duration::ZERO,
            1,
        ))
    };
    event(
        &crate::protocol::ProtocolInfo {
            protocol: 1793,
            build: 0,
        }
        .encode(),
    );
    let identity = [0x42; 36];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: false,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes([7; 16]),
    }
    .encode(opt_in)
    .unwrap();
    let reply = event(&claim);
    let info = first_match::GameInfo::decode(
        opt_in,
        &crate::protocol::decode_hex(&reply.messages[0].payload_hex),
    )
    .unwrap();
    assert_eq!(
        (
            info.level_name.as_str(),
            info.team_factions,
            info.role_team,
            info.maximum_points,
            info.current_points,
            info.game_type
        ),
        ("synthetic_escalation", [2, 0, 1], 2, [800; 3], [800; 3], 1)
    );
    // Faction 1 plays slot 2: its character is created on team 2's squads.
    event(&[0x00, 0x06, 0x80]);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.team(), 2);
    let initial = actor.initial_objects.as_ref().unwrap();
    let done = live_objects::to_v212(initial, 1, u32::MAX, &three_map());
    assert!(done.notes.is_empty(), "{:?}", done.notes);
}

/// Recorded before the third team existed (`d5b1bf1`).
const TWO_TEAM_GOLDEN: &[(&str, &str)] = &[
    (
        "prototype/game_info/0",
        "00040003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de00",
    ),
    (
        "prototype/game_info/1",
        "00040003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de01",
    ),
    (
        "prototype/game_info/2",
        "00040003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de02",
    ),
    (
        "prototype/game_info/3",
        "00040003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de03",
    ),
    ("prototype/score_change/0", "02077ffa40"),
    ("prototype/end_of_game/0/false", "01fe004080c100"),
    ("prototype/end_of_game/0/true", "01fe404080c100"),
    (
        "prototype/player_and_squad/0",
        "00070000000100000000000000210000021c30005e000a8085400254de5b9d1a195d1a58c0014001804080c1169696969696969696969696969696969696969696969696969696969696969696969696800080860101820284001b8082c0017fffffffffffffffffffffffff8004c001400000",
    ),
    (
        "prototype/player_squad_state/0",
        "00070000000100000000000000310000021c30005e000a8085400254de5b9d1a195d1a58c0014001804080c1169696969696969696969696969696969696969696969696969696969696969696969696800080860101820284000380829000202000dc0416000bfffffffffffffffffffffffffc0026000a0000",
    ),
    (
        "prototype/squad_assignment/0",
        "00070000000400000000000000010000000c700051010a8004a9bcb73a3432ba34b180028003008101822d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d000000",
    ),
    (
        "prototype/spawn_deadline/0",
        "000700000003000000000000001000000006f0000040003a9800",
    ),
    (
        "prototype/vehicle_deadline/0",
        "000700000001000000000000001000000006f0000020002bf200",
    ),
    (
        "prototype/squad_objective/0",
        "0007000000080000000000000020000000019000f00080018000",
    ),
    (
        "prototype/squad_roster/0",
        "000700000008000000000000002000000001900012000b0006fffffffffffffffffffffc001e000c0000",
    ),
    ("prototype/score_change/1", "0207fffa40"),
    ("prototype/end_of_game/1/false", "01fe804080c100"),
    ("prototype/end_of_game/1/true", "01fec04080c100"),
    (
        "prototype/player_and_squad/1",
        "00070000000100000000000000210000021c30005e000ac085400254de5b9d1a195d1a58c0014005804080c1169696969696969696969696969696969696969696969696969696969696969696969696800080860101820284005b8082c0017fffffffffffffffffffffffff8004c001400000",
    ),
    (
        "prototype/player_squad_state/1",
        "00070000000100000000000000310000021c30005e000ac085400254de5b9d1a195d1a58c0014005804080c1169696969696969696969696969696969696969696969696969696969696969696969696800080860101820284000380829000202002dc0416000bfffffffffffffffffffffffffc0026000a0000",
    ),
    (
        "prototype/squad_assignment/1",
        "00070000000400000000000000010000000c700051810a8004a9bcb73a3432ba34b18002800b008101822d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d000000",
    ),
    (
        "prototype/spawn_deadline/1",
        "000700000003000000000000001000000006f0000010000ea600",
    ),
    (
        "prototype/vehicle_deadline/1",
        "000700000001000000000000001000000006f0000008000afc80",
    ),
    (
        "prototype/squad_objective/1",
        "0007000000080000000000000020000000019001f00080018000",
    ),
    (
        "prototype/squad_roster/1",
        "000700000008000000000000002000000001900112000b0006fffffffffffffffffffffc001e000c0000",
    ),
    (
        "prototype/match_phase",
        "000700000006000000000000001000000008500000800180",
    ),
    (
        "prototype/objective_control",
        "00070000000900000000000002000000006130000206175b95fc000f000003e8800003e82c810001212175b95fc000f00000000800000002501000320e175b95fc000f00000005800000032000",
    ),
    (
        "prototype/objective_control_sequences",
        "00070000000900000000000002000000006130000206175b95fc000f000003e8800003e82c810001212175b95fc000f000000008000000025040000000a00000007000320e175b95fc000f00000005800000032000",
    ),
    (
        "prototype/objective_bootstrap/0",
        "00070000000900000000000002000000006130000206175b95fc000f000003e8800003e82c810001212175b95fc000f00000000800000002501000320e175b95fc000f00000005800000032000",
    ),
    (
        "prototype/objective_state",
        "00070000000400000000000002000000000590002208175b95fc000e010004214175b95fc000e000",
    ),
    (
        "retail/game_info/0",
        "00050003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de00",
    ),
    (
        "retail/game_info/1",
        "00050003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de01",
    ),
    (
        "retail/game_info/2",
        "00050003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de02",
    ),
    (
        "retail/game_info/3",
        "00050003000f73796e7468657469635f6c6576656c000004d20102032003e802ee03de03",
    ),
    ("retail/score_change/0", "02077ffa40"),
    ("retail/end_of_game/0/false", "01fe004080c100"),
    ("retail/end_of_game/0/true", "01fe404080c100"),
    (
        "retail/player_and_squad/0",
        "00080000000100000000000000108000010e18002f00054042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b400040430080c101400002000dc0416000bfffffffffffffffffffffffffc0026000a00000",
    ),
    (
        "retail/player_squad_state/0",
        "00080000000100000000000000188000010e18002f00054042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b400040430080c1014000020001c04148001010006e020b0005fffffffffffffffffffffffffe001300050000",
    ),
    (
        "retail/squad_assignment/0",
        "0008000000040000000000000000800000063800288085400254de5b9d1a195d1a58c0014001804080c1169696969696969696969696969696969696969696969696969696969696969696969696800000",
    ),
    (
        "retail/spawn_deadline/0",
        "00080000000300000000000000080000000378000020001d4c00",
    ),
    (
        "retail/vehicle_deadline/0",
        "000800000001000000000000000800000003780000100015f900",
    ),
    (
        "retail/squad_objective/0",
        "000800000008000000000000001000000000c80078004000c000",
    ),
    (
        "retail/squad_roster/0",
        "000800000008000000000000001000000000c80009000580037ffffffffffffffffffffe000f00060000",
    ),
    ("retail/score_change/1", "0207fffa40"),
    ("retail/end_of_game/1/false", "01fe804080c100"),
    ("retail/end_of_game/1/true", "01fec04080c100"),
    (
        "retail/player_and_squad/1",
        "00080000000100000000000000108000010e18002f00056042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b400040430080c101400002002dc0416000bfffffffffffffffffffffffffc0026000a00000",
    ),
    (
        "retail/player_squad_state/1",
        "00080000000100000000000000188000010e18002f00056042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b400040430080c1014000020001c04148001010016e020b0005fffffffffffffffffffffffffe001300050000",
    ),
    (
        "retail/squad_assignment/1",
        "000800000004000000000000000080000006380028c085400254de5b9d1a195d1a58c0014005804080c1169696969696969696969696969696969696969696969696969696969696969696969696800000",
    ),
    (
        "retail/spawn_deadline/1",
        "0008000000030000000000000008000000037800000800075300",
    ),
    (
        "retail/vehicle_deadline/1",
        "0008000000010000000000000008000000037800000400057e40",
    ),
    (
        "retail/squad_objective/1",
        "000800000008000000000000001000000000c800f8004000c000",
    ),
    (
        "retail/squad_roster/1",
        "000800000008000000000000001000000000c80089000580037ffffffffffffffffffffe000f00060000",
    ),
    (
        "retail/match_phase",
        "0008000000060000000000000008000000042800004000c0",
    ),
    (
        "retail/objective_control",
        "000800000009000000000000010000000030980001030badcafe0007800001f4400001f4164080009090badcafe00078000000040000000128080019070badcafe000780000002c0000001900000",
    ),
    (
        "retail/objective_control_sequences",
        "000800000009000000000000010000000030980001030badcafe0007800001f4400001f4164080009090badcafe000780000000400000001282000000050000000380019070badcafe000780000002c0000001900000",
    ),
    (
        "retail/objective_bootstrap/0",
        "000800000009000000000000010000000030980001030badcafe0007800001f4400001f4164080009090badcafe00078000000040000000128080019070badcafe000780000002c0000001900000",
    ),
    (
        "retail/objective_state",
        "000800000004000000000000010000000002c80011040badcafe000700800210a0badcafe0007000",
    ),
    (
        "v212/plain/game_info/0/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000000",
    ),
    ("v212/plain/game_info/0/1", "00050003"),
    ("v212/plain/game_info/0/2", "020e00125452"),
    (
        "v212/plain/game_info/1/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000200",
    ),
    ("v212/plain/game_info/1/1", "00050003"),
    ("v212/plain/game_info/1/2", "020e00125452"),
    (
        "v212/plain/game_info/2/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000400",
    ),
    ("v212/plain/game_info/2/1", "00050003"),
    ("v212/plain/game_info/2/2", "020e00125452"),
    (
        "v212/plain/game_info/3/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000500",
    ),
    ("v212/plain/game_info/3/1", "00050003"),
    ("v212/plain/game_info/3/2", "020e00125452"),
    ("v212/plain/score_change/0/0", "02193ffd20"),
    ("v212/plain/end_of_game/0/false/0", "020d0020406080"),
    ("v212/plain/end_of_game/0/true/0", "020d2020406080"),
    (
        "v212/plain/player_and_squad/0/0",
        "000800000001000000000000000410000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010006e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/plain/player_squad_state/0/0",
        "000800000001000000000000000610000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802000dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/plain/squad_assignment/0/0",
        "000800000004000000000000000010000000c7000510085400254de5b9d1a195d1a58c0014001804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/plain/spawn_deadline/0/0",
        "0008000000030000000000000002000000006f0000040003a98000",
    ),
    (
        "v212/plain/vehicle_deadline/0/0",
        "0008000000010000000000000002000000006f0000020002bf2000",
    ),
    (
        "v212/plain/squad_objective/0/0",
        "00080000000800000000000000040000000019000f000800180000",
    ),
    (
        "v212/plain/squad_roster/0/0",
        "0008000000080000000000000004000000001900012000b0006fffffffffffffffffffffc001e000c00000",
    ),
    ("v212/plain/score_change/1/0", "02197ffd20"),
    ("v212/plain/end_of_game/1/false/0", "020d4020406080"),
    ("v212/plain/end_of_game/1/true/0", "020d6020406080"),
    (
        "v212/plain/player_and_squad/1/0",
        "000800000001000000000000000410000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010016e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/plain/player_squad_state/1/0",
        "000800000001000000000000000610000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802002dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/plain/squad_assignment/1/0",
        "000800000004000000000000000010000000c7000514085400254de5b9d1a195d1a58c0014005804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/plain/spawn_deadline/1/0",
        "0008000000030000000000000002000000006f0000010000ea6000",
    ),
    (
        "v212/plain/vehicle_deadline/1/0",
        "0008000000010000000000000002000000006f0000008000afc800",
    ),
    (
        "v212/plain/squad_objective/1/0",
        "00080000000800000000000000040000000019001f000800180000",
    ),
    (
        "v212/plain/squad_roster/1/0",
        "0008000000080000000000000004000000001900112000b0006fffffffffffffffffffffc001e000c00000",
    ),
    (
        "v212/plain/match_phase/0",
        "00080000000600000000000000020000000085000008001800",
    ),
    (
        "v212/plain/objective_control/0",
        "000800000009000000000000004000000006130000206175b95fc000e0003000003e8800003e82c810001212175b95fc000e000100000000800000002501000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/plain/objective_control_sequences/0",
        "000800000009000000000000004000000006130000206175b95fc000e0003000003e8800003e82c810001212175b95fc000e0001000000008000000025040000000a00000007000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/plain/objective_bootstrap/0/0",
        "000800000009000000000000004000000006130000206175b95fc000e0003000003e8800003e82c810001212175b95fc000e000100000000800000002501000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/plain/objective_state/0",
        "000800000004000000000000004000000000590002208175b95fc000e0002010004214175b95fc000e000200",
    ),
    (
        "v212/sabotage/game_info/0/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000000",
    ),
    ("v212/sabotage/game_info/0/1", "00050003"),
    ("v212/sabotage/game_info/0/2", "020e00125452"),
    (
        "v212/sabotage/game_info/1/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000200",
    ),
    ("v212/sabotage/game_info/1/1", "00050003"),
    ("v212/sabotage/game_info/1/2", "020e00125452"),
    (
        "v212/sabotage/game_info/2/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000400",
    ),
    ("v212/sabotage/game_info/2/1", "00050003"),
    ("v212/sabotage/game_info/2/2", "020e00125452"),
    (
        "v212/sabotage/game_info/3/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000500",
    ),
    ("v212/sabotage/game_info/3/1", "00050003"),
    ("v212/sabotage/game_info/3/2", "020e00125452"),
    ("v212/sabotage/score_change/0/0", "02193ffd20"),
    ("v212/sabotage/end_of_game/0/false/0", "020d0020406080"),
    ("v212/sabotage/end_of_game/0/true/0", "020d2020406080"),
    (
        "v212/sabotage/player_and_squad/0/0",
        "000800000001000000000000000410000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010006e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/sabotage/player_squad_state/0/0",
        "000800000001000000000000000610000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802000dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/sabotage/squad_assignment/0/0",
        "000800000004000000000000000010000000c7000510085400254de5b9d1a195d1a58c0014001804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/sabotage/spawn_deadline/0/0",
        "0008000000030000000000000002000000006f0000040003a98000",
    ),
    (
        "v212/sabotage/vehicle_deadline/0/0",
        "0008000000010000000000000002000000006f0000020002bf2000",
    ),
    (
        "v212/sabotage/squad_objective/0/0",
        "00080000000800000000000000040000000019000f000800180000",
    ),
    (
        "v212/sabotage/squad_roster/0/0",
        "0008000000080000000000000004000000001900012000b0006fffffffffffffffffffffc001e000c00000",
    ),
    ("v212/sabotage/score_change/1/0", "02197ffd20"),
    ("v212/sabotage/end_of_game/1/false/0", "020d4020406080"),
    ("v212/sabotage/end_of_game/1/true/0", "020d6020406080"),
    (
        "v212/sabotage/player_and_squad/1/0",
        "000800000001000000000000000410000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010016e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/sabotage/player_squad_state/1/0",
        "000800000001000000000000000610000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802002dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/sabotage/squad_assignment/1/0",
        "000800000004000000000000000010000000c7000514085400254de5b9d1a195d1a58c0014005804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/sabotage/spawn_deadline/1/0",
        "0008000000030000000000000002000000006f0000010000ea6000",
    ),
    (
        "v212/sabotage/vehicle_deadline/1/0",
        "0008000000010000000000000002000000006f0000008000afc800",
    ),
    (
        "v212/sabotage/squad_objective/1/0",
        "00080000000800000000000000040000000019001f000800180000",
    ),
    (
        "v212/sabotage/squad_roster/1/0",
        "0008000000080000000000000004000000001900112000b0006fffffffffffffffffffffc001e000c00000",
    ),
    (
        "v212/sabotage/match_phase/0",
        "00080000000600000000000000020000000085000008001800",
    ),
    (
        "v212/sabotage/objective_control/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e020300000000800000002501000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/sabotage/objective_control_sequences/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e0203000000008000000025040000000a00000007000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/sabotage/objective_bootstrap/0/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e020300000000800000002501000320e175b95fc000e0003000000058000000320000",
    ),
    (
        "v212/sabotage/objective_state/0",
        "000800000004000000000000004000000000590002208175b95fc000e0002010004214175b95fc000e020000",
    ),
    (
        "v212/acquisition/game_info/0/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000000",
    ),
    ("v212/acquisition/game_info/0/1", "00050003"),
    ("v212/acquisition/game_info/0/2", "020e00125452"),
    (
        "v212/acquisition/game_info/1/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000200",
    ),
    ("v212/acquisition/game_info/1/1", "00050003"),
    ("v212/acquisition/game_info/1/2", "020e00125452"),
    (
        "v212/acquisition/game_info/2/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000400",
    ),
    ("v212/acquisition/game_info/2/1", "00050003"),
    ("v212/acquisition/game_info/2/2", "020e00125452"),
    (
        "v212/acquisition/game_info/3/0",
        "020c000f73796e7468657469635f6c6576656c000004d2000000000102ff00032003e8000002ee03de00000500",
    ),
    ("v212/acquisition/game_info/3/1", "00050003"),
    ("v212/acquisition/game_info/3/2", "020e00125452"),
    ("v212/acquisition/score_change/0/0", "02193ffd20"),
    ("v212/acquisition/end_of_game/0/false/0", "020d0020406080"),
    ("v212/acquisition/end_of_game/0/true/0", "020d2020406080"),
    (
        "v212/acquisition/player_and_squad/0/0",
        "000800000001000000000000000410000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010006e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/acquisition/player_squad_state/0/0",
        "000800000001000000000000000610000021c30005e000a8042a0012a6f2dce8d0cae8d2c6000a000c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802000dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/acquisition/squad_assignment/0/0",
        "000800000004000000000000000010000000c7000510085400254de5b9d1a195d1a58c0014001804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/acquisition/spawn_deadline/0/0",
        "0008000000030000000000000002000000006f0000040003a98000",
    ),
    (
        "v212/acquisition/vehicle_deadline/0/0",
        "0008000000010000000000000002000000006f0000020002bf2000",
    ),
    (
        "v212/acquisition/squad_objective/0/0",
        "00080000000800000000000000040000000019000f000800180000",
    ),
    (
        "v212/acquisition/squad_roster/0/0",
        "0008000000080000000000000004000000001900012000b0006fffffffffffffffffffffc001e000c00000",
    ),
    ("v212/acquisition/score_change/1/0", "02197ffd20"),
    ("v212/acquisition/end_of_game/1/false/0", "020d4020406080"),
    ("v212/acquisition/end_of_game/1/true/0", "020d6020406080"),
    (
        "v212/acquisition/player_and_squad/1/0",
        "000800000001000000000000000410000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010016e020b0005fffffffffffffffffffffffffe00130005000000",
    ),
    (
        "v212/acquisition/player_squad_state/1/0",
        "000800000001000000000000000610000021c30005e000aa042a0012a6f2dce8d0cae8d2c6000a002c02040608b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4b4000202180406080a000010000e020a4000802002dc0416000bfffffffffffffffffffffffffc0026000a000000",
    ),
    (
        "v212/acquisition/squad_assignment/1/0",
        "000800000004000000000000000010000000c7000514085400254de5b9d1a195d1a58c0014005804080c11696969696969696969696969696969696969696969696969696969696969696969696968000000",
    ),
    (
        "v212/acquisition/spawn_deadline/1/0",
        "0008000000030000000000000002000000006f0000010000ea6000",
    ),
    (
        "v212/acquisition/vehicle_deadline/1/0",
        "0008000000010000000000000002000000006f0000008000afc800",
    ),
    (
        "v212/acquisition/squad_objective/1/0",
        "00080000000800000000000000040000000019001f000800180000",
    ),
    (
        "v212/acquisition/squad_roster/1/0",
        "0008000000080000000000000004000000001900112000b0006fffffffffffffffffffffc001e000c00000",
    ),
    (
        "v212/acquisition/match_phase/0",
        "00080000000600000000000000020000000085000008001800",
    ),
    (
        "v212/acquisition/objective_control/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e020300000000800000002501000320e175b95fc000e0201000000058000000320000",
    ),
    (
        "v212/acquisition/objective_control_sequences/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e0203000000008000000025040000000a00000007000320e175b95fc000e0201000000058000000320000",
    ),
    (
        "v212/acquisition/objective_bootstrap/0/0",
        "000800000009000000000000004000000006130000206175b95fc000e0201000003e8800003e82c810001212175b95fc000e020300000000800000002501000320e175b95fc000e0201000000058000000320000",
    ),
    (
        "v212/acquisition/objective_state/0",
        "000800000004000000000000004000000000590002208175b95fc000e0002010004214175b95fc000e020000",
    ),
];
