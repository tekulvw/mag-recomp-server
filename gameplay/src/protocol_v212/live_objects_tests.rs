use super::*;
use crate::replication::{
    self, CharacterCreation, CharacterInfo, MagCharacterInfo, MatchPhase, MatchStateCreation,
    ObjectiveState, ObjectiveStateActor, ObjectiveStateDelta, ObjectiveStateSnapshot,
    PlayerAndSquad, SquadCreation, SquadOrders,
};
use crate::teams::TeamCount;
use crate::wire_profile::{WireProfile, WireProfileCatalog};

// Synthetic objects: invented names, indices and values only.
fn retail() -> WireProfile {
    WireProfileCatalog::embedded().profile(20231).unwrap()
}
fn snapshot(team: u8) -> Vec<u8> {
    let squad_index = u16::from(team) * 16 + 2;
    PlayerAndSquad {
        sequence: 1,
        timestamp_ms: 77,
        player: CharacterCreation {
            object_index: 5,
            owner_index: 5,
            info: CharacterInfo {
                team,
                faction: 2,
                character_class: 21,
                name: "Synthetic".into(),
                client_index: 5,
                squad_index,
                account_id: 6,
                np_identity: [0x11; 36],
            },
            mag_info: MagCharacterInfo {
                nominations: 1,
                level: 9,
                leadership_level: 2,
                skill_specialty: 0,
                head_id: 3,
                voice_id: 4,
            },
            skills: Some([1, 2, 3, 4, 5]),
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
                u16::MAX,
            ],
            leader_index: 5,
        },
    }
    .encode_with_match_state_with_profile(
        &MatchStateCreation {
            object_index: 0,
            owner_index: 0x105,
            phase: MatchPhase::Playing,
        },
        retail(),
    )
    .unwrap()
}

/// Reads a 2.12 header and returns the reader positioned at the first list.
fn header_212(bytes: &[u8]) -> (BitIn<'_>, u32, u32) {
    let mut bits = BitIn::new(bytes);
    assert_eq!(bits.read(16).unwrap(), 0x0008);
    let sequence = bits.read(32).unwrap() as u32;
    bits.read(32).unwrap();
    bits.read(16).unwrap();
    let mask = bits.read(V212_TYPE_BITS).unwrap() as u32;
    bits.read(32).unwrap();
    (bits, sequence, mask)
}

#[test]
fn a_join_snapshot_follows_the_212_field_lists() {
    let v1 = snapshot(1);
    let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, sequence, mask) = header_212(&done.bytes);
    assert_eq!(sequence, 1);
    // Character 3, GameState 7 → 8, Squad 8 → 9.
    assert_eq!(mask, 1 << 3 | 1 << 8 | 1 << 9);
    // Character: 23 fields.
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 5);
    for field in 0..23 {
        let changed = b.read(1).unwrap();
        match field {
            0 => assert_eq!((changed, b.read(1).unwrap()), (1, 1)),
            1 => assert_eq!((changed, b.read(16).unwrap()), (1, 5)),
            3 => {
                assert_eq!(changed, 1);
                // Team is two bits wide.
                assert_eq!(b.read(2).unwrap(), 1);
                assert_eq!(b.read(8).unwrap(), 2);
                assert_eq!(b.read(8).unwrap(), 21);
                let name = b.read(16).unwrap();
                assert_eq!(name, 9);
                for _ in 0..name {
                    b.read(8).unwrap();
                }
                assert_eq!(b.read(16).unwrap(), 5);
                assert_eq!(b.read(16).unwrap(), 18);
                assert_eq!(b.read(32).unwrap(), 6);
                for _ in 0..36 {
                    assert_eq!(b.read(8).unwrap(), 0x11);
                }
            }
            // The new owner-only bool stays at its constructor value.
            15 => assert_eq!(changed, 0),
            // MagInfo moved from 18 to 19 with the retail extension bytes.
            19 => {
                assert_eq!(changed, 1);
                assert_eq!(b.read(8).unwrap(), 1);
                assert_eq!(b.read(8).unwrap(), 9);
                b.read(64 - 16).unwrap();
            }
            // Skills moved from 20 to 21.
            21 => {
                assert_eq!(changed, 1);
                for word in 1..=5 {
                    assert_eq!(b.read(32).unwrap(), word);
                }
            }
            _ => assert_eq!(changed, 0, "character field {field}"),
        }
    }
    assert_eq!(b.read(1).unwrap(), 0);
    // GameState: 12 fields, phase at 4.
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 0);
    for field in 0..12 {
        let changed = b.read(1).unwrap();
        match field {
            0 => assert_eq!((changed, b.read(1).unwrap()), (1, 1)),
            1 => assert_eq!((changed, b.read(16).unwrap()), (1, 0x105)),
            4 => assert_eq!(
                (changed, b.read(16).unwrap()),
                (1, MatchPhase::Playing as u64)
            ),
            _ => assert_eq!(changed, 0, "game state field {field}"),
        }
    }
    assert_eq!(b.read(1).unwrap(), 0);
    // Squad: 28 fields plus one (signed char, u16) entry.
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 18);
    for field in 0..30 {
        let changed = b.read(1).unwrap();
        match field {
            0 => assert_eq!((changed, b.read(1).unwrap()), (1, 1)),
            1 => assert_eq!((changed, b.read(16).unwrap()), (1, 0x105)),
            2 => assert_eq!((changed, b.read(16).unwrap()), (1, 5)),
            3..=9 => assert_eq!((changed, b.read(16).unwrap()), (1, 0xffff)),
            10 => assert_eq!((changed, b.read(16).unwrap()), (1, 5)),
            _ => assert_eq!(changed, 0, "squad field {field}"),
        }
    }
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);
}

#[test]
fn transcoding_back_restores_the_engine_bytes() {
    let profile = retail();
    let orders = SquadOrders {
        sequence: 9,
        timestamp_ms: 900,
        squad_index: 16,
        tagged_object: Some(0x0c80_1234),
        waypoint_position: Some(replication::CharacterPosition {
            x: 1.5,
            y: -2.25,
            z: 3.0,
        }),
        waypoint_active: Some(true),
    }
    .encode_with_profile(profile)
    .unwrap();
    for v1 in [snapshot(0), snapshot(1), orders] {
        for entries in [1, 3] {
            let up = to_v212(&v1, entries, u32::MAX, &IndexMap::default());
            assert!(up.notes.is_empty(), "{:?}", up.notes);
            let back = to_v1(&up.bytes, entries, &IndexMap::default()).unwrap();
            assert_eq!(back.bytes, v1);
            // The engine's own decoder accepts the result.
            replication::ObjectUpdate::decode_with_profile(&back.bytes, profile).unwrap();
        }
    }
}

#[test]
fn squad_orders_renumber_the_tagged_handle() {
    let v1 = SquadOrders {
        sequence: 3,
        timestamp_ms: 30,
        squad_index: 16,
        tagged_object: Some(0x0c80_0007),
        waypoint_position: None,
        waypoint_active: None,
    }
    .encode_with_profile(retail())
    .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 9);
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 16);
    for field in 0..13 {
        assert_eq!(b.read(1).unwrap(), 0, "{field}");
    }
    assert_eq!(b.read(1).unwrap(), 1);
    // Objective 12 → 13.
    assert_eq!(b.read(32).unwrap(), 0x0d80_0007);
}

#[test]
fn the_v1_squad_entry_is_entry_zero_or_dropped() {
    // v1.0 Squad field 24 (signed char) changed, nothing else.
    let mut bits = replication::BitWriter::with_profile(retail());
    replication::UpdateHeader {
        sequence: 6,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 8,
        timestamp_ms: 60,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(16, 16).unwrap();
    for field in 0..26 {
        bits.write(u32::from(field == 24), 1).unwrap();
        if field == 24 {
            bits.write(0xf6, 8).unwrap();
        }
    }
    bits.write(0, 1).unwrap();
    let v1 = bits.finish();
    for entries in [1, 2] {
        let done = to_v212(&v1, entries, u32::MAX, &IndexMap::default());
        assert!(done.notes.is_empty());
        let (mut b, _, _) = header_212(&done.bytes);
        b.read(17).unwrap();
        for field in 0..28 + 2 * usize::from(entries) {
            let changed = b.read(1).unwrap();
            if field == 28 {
                assert_eq!((changed, b.read(8).unwrap()), (1, 0xf6));
            } else {
                assert_eq!(changed, 0, "{field}");
            }
        }
        assert_eq!(b.read(1).unwrap(), 0);
        assert!(b.remaining() < 8);
    }
    let done = to_v212(&v1, 0, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_field_without_212_slot"]);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 9);
    b.read(17).unwrap();
    for _ in 0..28 {
        assert_eq!(b.read(1).unwrap(), 0);
    }
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);
}

#[test]
fn objectives_keep_their_fields_under_the_new_number() {
    let profile = retail();
    let v1 = ObjectiveStateSnapshot {
        sequence: 4,
        timestamp_ms: 40,
        objectives: vec![ObjectiveStateDelta {
            object_index: 10,
            state_actor: ObjectiveStateActor {
                state: ObjectiveState::Activating,
                change_time_ms: 123,
                actor_index: 7,
            },
        }],
    }
    .encode_with_profile(profile)
    .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 13);
    // Objective #10: fields 0 and 1 unchanged, field 2 the 2.12 StateActor
    // (state, change time, actor, then two new u8 members), 3..10 unchanged.
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 10);
    assert_eq!(b.read(3).unwrap(), 0b001);
    assert_eq!(b.read(8).unwrap(), ObjectiveState::Activating as u64);
    assert_eq!(b.read(32).unwrap(), 123);
    assert_eq!(b.read(16).unwrap(), 7);
    assert_eq!(b.read(16).unwrap(), 0);
    assert_eq!(b.read(8).unwrap(), 0);
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);
    assert_eq!(
        to_v1(&done.bytes, 1, &IndexMap::default()).unwrap().bytes,
        v1
    );
}

#[test]
fn types_without_a_212_layout_are_dropped() {
    let profile = retail();
    // A platoon (v1.0 type 10) list on its own: the update keeps its sequence.
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence: 12,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 10,
        timestamp_ms: 5,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(2, 16).unwrap();
    for _ in 0..13 {
        bits.write(0, 1).unwrap();
    }
    bits.write(0, 1).unwrap();
    let done = to_v212(&bits.finish(), 1, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_platoon_abilities_unordered"]);
    let (b, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (12, 0));
    assert!(b.remaining() < 8);

    // A dropped type without a parsed v1.0 list (AiSquad) in front of a
    // needed one cannot be skipped: the header alone goes out, with the reason.
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence: 13,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 | 1 << 3,
        timestamp_ms: 5,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(0, 16).unwrap();
    let done = to_v212(&bits.finish(), 1, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_object_schema_unverified"]);
    let (_, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (13, 0));
}

fn vehicle_damage() -> replication::VehicleDamage {
    replication::VehicleDamage {
        last_location_and_type: 3,
        health_quarter_points: 4000,
        conditions: 4,
        last_attacker: 0x0380_0002,
        last_source_object: 0x0d80_0001,
        last_user_data: 9,
    }
}
fn emplacement(index: u16, spawn_point_index: u16) -> replication::DefensiveEmplacementCreation {
    replication::DefensiveEmplacementCreation {
        sequence: 20,
        timestamp_ms: 5,
        object_index: index,
        owner_index: 0x105,
        vehicle_type_token: 0x1234_5678,
        faction: 2,
        modifier: 1,
        state: replication::VehicleState::Operational,
        turret_owners: [u16::MAX, u16::MAX],
        damage: vehicle_damage(),
        team: 1,
        spawn_point_index,
    }
}

/// Engine-written vehicle lists, alone in their update: each one is parsed to
/// its exact end (the transcoder checks the trailing bits) and dropped.
#[test]
fn engine_vehicle_lists_are_parsed_to_their_end_and_dropped() {
    let profile = retail();
    let definition = crate::hospital_turret_wire::InventoryDefinition {
        version: 2,
        items: [Some(1107), Some(1108), None],
    };
    let turret = crate::hospital_turret_wire::Fields {
        yaw: Some(crate::hospital_turret_wire::Yaw::new(0x401).unwrap()),
        pitch: Some(crate::hospital_turret_wire::Pitch::new(0x21).unwrap()),
        primary: Some(replication::InventoryItem {
            inventory_update_id: 2,
            gear_slot: 0,
            ammo_pool: 0,
            ammo_count: 200,
            reloading: false,
        }),
        secondary: None,
        overheat_info: Some(7),
    };
    let updates = [
        replication::DefensiveEmplacementCreation::encode_list_with_profile(
            20,
            5,
            &[emplacement(0, 3), emplacement(4, 9)],
            profile,
        )
        .unwrap(),
        crate::hospital_turret_wire::encode_updates(
            21,
            5,
            &[crate::hospital_turret_wire::ServerUpdate {
                index: 4,
                definition: Some(definition),
                fields: turret,
            }],
            profile,
        )
        .unwrap()
        .remove(0),
        crate::domination_helo::HeloCreation {
            base: emplacement(1, 5),
            flight_state: crate::domination_helo::FlightState::Inbound,
            path_elapsed: 17,
        }
        .encode(profile)
        .unwrap(),
        crate::ground_vehicles::OwnerDynamics {
            index: 2,
            position: Some(replication::CharacterPosition {
                x: 100.,
                y: -3.,
                z: 50.,
            }),
            rotation_xyzw: Some([0., 0.5, 0., -0.5]),
            brake: Some(true),
            throttle: Some(-0.75),
            smoke_screen: Some(false),
        }
        .encode_relay(profile, 5)
        .unwrap(),
    ];
    for v1 in updates {
        let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
        assert_eq!(done.notes, ["v212_vehicle_dropped"]);
        let (b, _, mask) = header_212(&done.bytes);
        assert_eq!(mask, 0);
        assert!(b.remaining() < 8);
    }
}

/// A ground vehicle list in front of a Character list, and an emplacement
/// list behind it: the Character still goes out.
#[test]
fn vehicle_lists_no_longer_blank_the_update() {
    let profile = retail();
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence: 30,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 1 | 1 << 3 | 1 << 13,
        timestamp_ms: 5,
    }
    .encode(&mut bits)
    .unwrap();
    // Ground vehicle #2: owner and throttle.
    bits.write(1, 1).unwrap();
    bits.write(2, 16).unwrap();
    for field in 0..30 {
        match field {
            1 => {
                bits.write(1, 1).unwrap();
                bits.write(7, 16).unwrap();
            }
            28 => {
                bits.write(1, 1).unwrap();
                bits.write(0x155, 10).unwrap();
            }
            _ => bits.write(0, 1).unwrap(),
        }
    }
    bits.write(0, 1).unwrap();
    // Character #7: state only.
    bits.write(1, 1).unwrap();
    bits.write(7, 16).unwrap();
    for field in 0..22 {
        bits.write(u32::from(field == 4), 1).unwrap();
        if field == 4 {
            bits.write(0xdead_beef, 32).unwrap();
        }
    }
    bits.write(0, 1).unwrap();
    // Emplacement #3: damage only.
    bits.write(1, 1).unwrap();
    bits.write(3, 16).unwrap();
    for field in 0..25 {
        bits.write(u32::from(field == 18), 1).unwrap();
        if field == 18 {
            vehicle_damage().encode(&mut bits).unwrap();
        }
    }
    bits.write(0, 1).unwrap();
    let done = to_v212(&bits.finish(), 1, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_vehicle_dropped"]);
    let (mut b, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (30, 1 << 3));
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 7);
    for field in 0..23 {
        assert_eq!(b.read(1).unwrap(), u64::from(field == 4), "field {field}");
        if field == 4 {
            assert_eq!(b.read(32).unwrap(), 0xdead_beef);
        }
    }
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);

    // A vehicle list that sets a field the engine never writes still refuses.
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence: 31,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 13,
        timestamp_ms: 5,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(0, 16).unwrap();
    for field in 0..23 {
        bits.write(u32::from(field == 22), 1).unwrap();
    }
    let done = to_v212(&bits.finish(), 1, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_unknown_field_codec"]);
}

#[test]
fn a_client_character_update_loses_only_the_new_bool() {
    // A 2.12 owner update: position (5) and the new bool (15).
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(41, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 3, V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(5, 16).unwrap();
    for field in 0..23 {
        match field {
            5 => {
                b.write(1, 1).unwrap();
                b.write(100 * 32, 16).unwrap();
                b.write(0, 1).unwrap();
                b.write(3 * 32, 16).unwrap();
                b.write(100 * 32, 16).unwrap();
            }
            15 => b.write(0b11, 2).unwrap(),
            _ => b.write(0, 1).unwrap(),
        }
    }
    b.write(0, 1).unwrap();
    let done = to_v1(&b.finish(), 1, &IndexMap::default()).unwrap();
    assert_eq!(done.notes, ["v212_new_field_stripped"]);
    let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, retail()).unwrap();
    assert_eq!(update.header.sequence, 41);
    let fields = crate::player_tracking::ClientCharacterFields::decode_for_owner_with_profile(
        &update,
        5,
        retail(),
    )
    .unwrap();
    assert_eq!(
        fields.position,
        Some(replication::CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.
        })
    );
}

#[test]
fn client_updates_naming_types_v1_lacks_are_refused_unless_empty() {
    for (bit, list) in [(21u32, 1u64), (7, 1)] {
        let mut b = BitOut::new();
        b.write(0x0008, 16).unwrap();
        b.write(1, 32).unwrap();
        b.write(0, 32 + 16).unwrap();
        b.write(1 << bit, V212_TYPE_BITS).unwrap();
        b.write(0, 32).unwrap();
        b.write(list, 1).unwrap();
        b.write(0, 16).unwrap();
        assert_eq!(
            to_v1(&b.finish(), 1, &IndexMap::default()).unwrap_err(),
            "v212_object_type_new"
        );
    }
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(1, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 21, V212_TYPE_BITS).unwrap();
    b.write(0, 32).unwrap();
    b.write(0, 1).unwrap();
    let done = to_v1(&b.finish(), 1, &IndexMap::default()).unwrap();
    let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, retail()).unwrap();
    assert_eq!(update.header.object_type_mask, 0);
}

#[test]
fn handles_and_types_renumber_both_ways() {
    for (v1, v212) in [
        (0x0380_0004, 0x0380_0004),
        (0x0780_0000, 0x0880_0000),
        (0x0c80_0005, 0x0d80_0005),
        (0x0d80_0001, 0x0e80_0001),
        (0x1380_0002, 0x1480_0002),
        // Entity families past the replication types: spawn point 35 → 39,
        // static supply provider 42 → 45.
        (0x2380_0005, 0x2780_0005),
        (0x2a80_0011, 0x2d80_0011),
    ] {
        assert_eq!(handle_to_v212(v1), v212);
        assert_eq!(handle_to_v1(v212), Ok(v1));
    }
    // A 2.12 handle carrying a renumbered family's v1.0 number names some
    // other 2.12 family; the engine would read it as a spawn point or supply.
    for alias in [0x2380_0001, 0x2a80_0001] {
        assert_eq!(handle_to_v1(alias), Err("v212_handle_family_without_v1"));
    }
    // Families with no known renumbering keep their number both ways.
    assert_eq!(handle_to_v212(0x3080_0002), 0x3080_0002);
    assert_eq!(handle_to_v1(0x3080_0002), Ok(0x3080_0002));
    for (v1, v212) in RENUMBERED_FAMILIES {
        assert_eq!(family_to_v212(v1), Some(v212));
        assert_eq!(family_to_v1(v212), Some(v1));
        // Neither side collides with a replication type.
        assert_eq!(type_to_v212(v1), None);
        assert_eq!(type_to_v1(v212), None);
    }
    for sentinel in [u32::MAX, 0, 0x0000_0012] {
        assert_eq!(handle_to_v212(sentinel), sentinel);
        assert_eq!(handle_to_v1(sentinel), Ok(sentinel));
    }
    for new in [0x0780_0001, 0x1580_0000, 0x1680_0000] {
        assert_eq!(handle_to_v1(new), Err("v212_handle_type_without_v1"));
    }
    assert_eq!(field_to_v212(3, 14, 1, TeamCount::TWO), Some(14));
    assert_eq!(field_to_v212(3, 15, 1, TeamCount::TWO), Some(16));
    assert_eq!(field_to_v1(3, 15, 1, TeamCount::TWO), None);
    assert_eq!(field_to_v1(3, 22, 1, TeamCount::TWO), Some(21));
    assert_eq!(field_to_v212(7, 9, 1, TeamCount::TWO), Some(11));
    assert_eq!(field_to_v212(8, 24, 0, TeamCount::TWO), None);
    assert_eq!(field_to_v212(8, 24, 2, TeamCount::TWO), Some(28));
}

#[test]
fn filtered_types_are_parsed_past_and_dropped() {
    let v1 = snapshot(1);
    // Character and Squad only: GameState is parsed past and noted.
    let done = to_v212(&v1, 1, 1 << 3 | 1 << 9, &IndexMap::default());
    assert_eq!(done.notes, ["v212_type_filtered"]);
    let (_, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 3 | 1 << 9);
    // Back to v1.0 it is the snapshot without its GameState list.
    let back = to_v1(&done.bytes, 1, &IndexMap::default()).unwrap();
    let update = replication::ObjectUpdate::decode_with_profile(&back.bytes, retail()).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 3 | 1 << 8);
    // Nothing allowed: the header alone, same sequence.
    let done = to_v212(&v1, 1, 0, &IndexMap::default());
    let (b, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (1, 0));
    assert!(b.remaining() < 8);
}

#[test]
fn index_maps_move_squads_objectives_and_their_handles() {
    let map = IndexMap::default()
        .with(IndexKind::Squad, "18=40, 2=41")
        .unwrap()
        .with(IndexKind::Objective, "7=300")
        .unwrap();
    assert_eq!(map.describe(IndexKind::Squad), "18=40,2=41");
    // The join snapshot: the character's squad and the squad list index move.
    let v1 = snapshot(1);
    let done = to_v212(&v1, 1, u32::MAX, &map);
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, v1);
    let (mut b, _, _) = header_212(&done.bytes);
    b.read(1 + 16).unwrap();
    for field in 0..23 {
        if b.read(1).unwrap() == 0 {
            continue;
        }
        match field {
            0 => assert_eq!(b.read(1).unwrap(), 1),
            1 => assert_eq!(b.read(16).unwrap(), 5),
            3 => {
                b.read(2 + 16).unwrap();
                let name = b.read(16).unwrap();
                for _ in 0..name {
                    b.read(8).unwrap();
                }
                b.read(16).unwrap();
                assert_eq!(b.read(16).unwrap(), 40);
                b.read(32).unwrap();
                for _ in 0..36 {
                    b.read(8).unwrap();
                }
            }
            19 => {
                b.read(64).unwrap();
            }
            21 => {
                for _ in 0..5 {
                    b.read(32).unwrap();
                }
            }
            _ => panic!("field {field}"),
        }
    }
    // A squad tag of objective 7 → objective handle 300 under the new type.
    let orders = SquadOrders {
        sequence: 3,
        timestamp_ms: 30,
        squad_index: 18,
        tagged_object: Some(0x0c80_0007),
        waypoint_position: None,
        waypoint_active: None,
    }
    .encode_with_profile(retail())
    .unwrap();
    let done = to_v212(&orders, 1, u32::MAX, &map);
    let (mut b, _, _) = header_212(&done.bytes);
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 40);
    for _ in 0..13 {
        b.read(1).unwrap();
    }
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(32).unwrap(), 0x0d80_012c);
    assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, orders);
    // Bad lists are refused.
    for bad in ["1", "1=2,1=3", "1=2,3=2", "a=1", "65535=1"] {
        assert!(
            IndexMap::default().with(IndexKind::Objective, bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn the_full_game_state_update_sends_every_field() {
    let mut state = GameStateFields::default();
    assert!(!state.observe(&[0x00, 0x0c, 0, 0], 1, &IndexMap::default()));
    assert!(state.observe(&snapshot(0), 1, &IndexMap::default()));
    assert_eq!(state.sequence, 1);
    assert_eq!(state.values[4], Some(MatchPhase::Playing as u128));
    for flags in [None, Some(0xa5u8)] {
        let wire = state.full_update(flags);
        let (mut b, sequence, mask) = header_212(&wire);
        assert_eq!((sequence, mask), (1, 1 << 8));
        assert_eq!(b.read(1).unwrap(), 1);
        assert_eq!(b.read(16).unwrap(), 0);
        for (index, width) in GAME_STATE_WIDTHS.into_iter().enumerate() {
            assert_eq!(b.read(1).unwrap(), 1, "field {index}");
            let high = if width > 64 {
                b.read(width - 64).unwrap()
            } else {
                0
            };
            let value = u128::from(high) << 64 | u128::from(b.read(width.min(64)).unwrap());
            let expected = match index {
                0 => 1,
                1 => 0x105,
                4 => MatchPhase::Playing as u128,
                11 => flags.map_or(0, u128::from),
                _ => 0,
            };
            assert_eq!(value, expected, "field {index}");
        }
        assert_eq!(b.read(1).unwrap(), 0);
        assert!(b.remaining() < 8);
    }
}

#[test]
fn objective_states_renumber_both_ways() {
    let profile = retail();
    let v1 = ObjectiveStateSnapshot {
        sequence: 4,
        timestamp_ms: 40,
        objectives: vec![ObjectiveStateDelta {
            object_index: 3,
            state_actor: ObjectiveStateActor {
                state: ObjectiveState::Deactivated,
                change_time_ms: 9,
                actor_index: 0xffff,
            },
        }],
    }
    .encode_with_profile(profile)
    .unwrap();
    let map = IndexMap::default().with_states("1=5, 2=6").unwrap();
    assert_eq!(map.describe_states(), "1=5,2=6");
    let done = to_v212(&v1, 1, u32::MAX, &map);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 13);
    // present, index 3, fields 0 and 1 unchanged, field 2 changed.
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 3);
    assert_eq!(b.read(3).unwrap(), 0b001);
    assert_eq!(b.read(8).unwrap(), 5);
    assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, v1);
    assert!(IndexMap::default().with_states("1").is_err());
    assert!(IndexMap::default().with_states("1=300").is_err());
}

#[test]
fn the_state_actor_names_the_owner_and_the_controlling_team() {
    let profile = retail();
    let update = |state| {
        ObjectiveStateSnapshot {
            sequence: 4,
            timestamp_ms: 40,
            objectives: vec![ObjectiveStateDelta {
                object_index: 3,
                state_actor: ObjectiveStateActor {
                    state,
                    change_time_ms: 9,
                    actor_index: 0xffff,
                },
            }],
        }
        .encode_with_profile(profile)
        .unwrap()
    };
    let map = IndexMap::default().with_objective_owners([(3, 1), (4, 0)]);
    for (state, expected) in [
        (ObjectiveState::Deactivated, [1, 1]),
        (ObjectiveState::Activating, [1, 1]),
        (ObjectiveState::Activated, [1, 0]),
        (ObjectiveState::Completed, [1, 0]),
        (ObjectiveState::Retaken, [1, 1]),
    ] {
        let v1 = update(state);
        let done = to_v212(&v1, 1, u32::MAX, &map);
        let (mut b, _, _) = header_212(&done.bytes);
        b.read(1 + 16 + 3).unwrap();
        b.read(8 + 32 + 16).unwrap();
        assert_eq!(
            [b.read(8).unwrap() as u8, b.read(8).unwrap() as u8],
            expected,
            "{state:?}"
        );
        assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, v1);
    }
    // An override wins for every objective.
    let forced = map.with_state_extra([2, 2]);
    let done = to_v212(&update(ObjectiveState::Completed), 1, u32::MAX, &forced);
    let (mut b, _, _) = header_212(&done.bytes);
    b.read(1 + 16 + 3).unwrap();
    b.read(8 + 32 + 16).unwrap();
    assert_eq!(b.read(16).unwrap(), 0x0202);
}

#[test]
fn the_state_actor_rule_is_the_client_verified_sabotage_one() {
    // The client-verified Sabotage rule, used by every mode: owner is the
    // catalog owner; attackers control states 3, 4, 7 and 10.
    let profile = retail();
    let map = IndexMap::default().with_objective_owners([(3, 1)]);
    for raw in 0..=12u8 {
        let state = [
            ObjectiveState::Inactive,
            ObjectiveState::Deactivated,
            ObjectiveState::Activating,
            ObjectiveState::Activated,
            ObjectiveState::Deactivating,
            ObjectiveState::Repairing,
            ObjectiveState::Repaired,
            ObjectiveState::Completed,
            ObjectiveState::Failed,
            ObjectiveState::Locked,
            ObjectiveState::Retaking,
            ObjectiveState::Retaken,
            ObjectiveState::CancelRetaken,
        ][usize::from(raw)];
        let v1 = ObjectiveStateSnapshot {
            sequence: 4,
            timestamp_ms: 40,
            objectives: vec![ObjectiveStateDelta {
                object_index: 3,
                state_actor: ObjectiveStateActor {
                    state,
                    change_time_ms: 9,
                    actor_index: 0xffff,
                },
            }],
        }
        .encode_with_profile(profile)
        .unwrap();
        let done = to_v212(&v1, 1, u32::MAX, &map);
        let (mut b, _, _) = header_212(&done.bytes);
        b.read(1 + 16 + 3).unwrap();
        assert_eq!(b.read(8).unwrap(), u64::from(raw));
        b.read(32 + 16).unwrap();
        let controller = if matches!(raw, 3 | 4 | 7 | 10) { 0 } else { 1 };
        assert_eq!(
            [b.read(8).unwrap() as u8, b.read(8).unwrap() as u8],
            [1, controller],
            "{state:?}"
        );
    }
}

#[test]
fn interdiction_state_actor_keeps_static_owner_and_tracks_each_capture_state() {
    let map = IndexMap::default()
        .with_objective_owners([(3, 1), (4, 0)])
        .with_interdiction_objectives([0, 1, 2]);
    let update = |index, state| {
        ObjectiveStateSnapshot {
            sequence: 4,
            timestamp_ms: 40,
            objectives: vec![ObjectiveStateDelta {
                object_index: index,
                state_actor: ObjectiveStateActor {
                    state,
                    change_time_ms: 9,
                    actor_index: 0xffff,
                },
            }],
        }
        .encode_with_profile(retail())
        .unwrap()
    };
    let teams = |bytes: &[u8]| {
        let (mut bits, _, _) = header_212(bytes);
        bits.read(1 + 16 + 3).unwrap();
        bits.read(8 + 32 + 16).unwrap();
        [bits.read(8).unwrap() as u8, bits.read(8).unwrap() as u8]
    };
    // Unused Interdiction states keep the static owner; every capture state
    // has an explicit controller, including neutral and cancelled retakes.
    let states = [
        (ObjectiveState::Inactive, 1),
        (ObjectiveState::Deactivated, 1),
        (ObjectiveState::Activating, 0),
        (ObjectiveState::Activated, 0),
        (ObjectiveState::Deactivating, 1),
        (ObjectiveState::Repairing, 1),
        (ObjectiveState::Repaired, 1),
        (ObjectiveState::Completed, 0),
        (ObjectiveState::Failed, 1),
        (ObjectiveState::Locked, 1),
        (ObjectiveState::Retaking, 1),
        (ObjectiveState::Retaken, 1),
        (ObjectiveState::CancelRetaken, 0),
        (ObjectiveState::Neutral, 0xff),
    ];
    for index in [0, 1, 2] {
        for (state, controller) in states {
            let v1 = update(index, state);
            let out = to_v212(&v1, 1, u32::MAX, &map);
            assert_eq!(
                teams(&out.bytes),
                [1, controller],
                "post {index}: {state:?}"
            );
            assert_eq!(to_v1(&out.bytes, 1, &map).unwrap().bytes, v1);
        }
    }
    // Unlisted objectives retain the legacy Sabotage rule and their own owner.
    for (index, state, expected) in [
        (3, ObjectiveState::Activating, [1, 1]),
        (3, ObjectiveState::Retaking, [1, 0]),
        (4, ObjectiveState::Neutral, [0, 0]),
    ] {
        assert_eq!(
            teams(&to_v212(&update(index, state), 1, u32::MAX, &map).bytes),
            expected
        );
    }
    let forced = map.with_state_extra([2, 2]);
    assert_eq!(
        teams(&to_v212(&update(0, ObjectiveState::Neutral), 1, u32::MAX, &forced).bytes),
        [2, 2]
    );
}

#[test]
fn acquisition_arrivals_and_locked_captures_stay_with_the_attackers() {
    // SYNTHETIC: objective 3 is an Arrival the catalog names no owner for,
    // objective 4 a capture; both owned by team 1 in the Acquisition setup.
    let profile = retail();
    let update = |index: u16, state| {
        ObjectiveStateSnapshot {
            sequence: 4,
            timestamp_ms: 40,
            objectives: vec![ObjectiveStateDelta {
                object_index: index,
                state_actor: ObjectiveStateActor {
                    state,
                    change_time_ms: 9,
                    actor_index: 0xffff,
                },
            }],
        }
        .encode_with_profile(profile)
        .unwrap()
    };
    let sides = |map: &IndexMap, index, state| {
        let done = to_v212(&update(index, state), 1, u32::MAX, map);
        let (mut b, _, _) = header_212(&done.bytes);
        b.read(1 + 16 + 3).unwrap();
        b.read(8 + 32 + 16).unwrap();
        [b.read(8).unwrap() as u8, b.read(8).unwrap() as u8]
    };
    let before = IndexMap::default().with_objective_owners([(4, 1)]);
    assert_eq!(
        sides(&before, 3, ObjectiveState::Completed),
        [0, 1],
        "the old, wrong sides"
    );
    let map = before.with_acquisition_objectives([(3, 1, true), (4, 1, false)]);
    // An enabled Arrival: its Escort is in transit, the attackers' badge.
    assert_eq!(sides(&map, 3, ObjectiveState::Deactivated), [1, 0]);
    // A capture before it is taken stays the defenders'.
    assert_eq!(sides(&map, 4, ObjectiveState::Deactivated), [1, 1]);
    assert_eq!(
        sides(&map, 3, ObjectiveState::Completed),
        [1, 0],
        "delivered by team 0"
    );
    assert_eq!(sides(&map, 3, ObjectiveState::Locked), [1, 0]);
    assert_eq!(
        sides(&map, 4, ObjectiveState::Locked),
        [1, 0],
        "captured, then locked"
    );
    // Other objectives keep the Sabotage rule for Locked.
    let other = IndexMap::default().with_objective_owners([(5, 1)]);
    assert_eq!(sides(&other, 5, ObjectiveState::Locked), [1, 1]);
}

#[test]
fn deployable_lists_parse_fields_and_reject_trailing_bytes() {
    for kind in [4, 5] {
        let mut bits = replication::BitWriter::with_profile(retail());
        replication::UpdateHeader {
            sequence: 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 1 << kind,
            timestamp_ms: 42,
        }
        .encode(&mut bits)
        .unwrap();
        // One inactive row, all other fields unchanged, followed by list end.
        bits.write(1, 1).unwrap();
        bits.write(3, 16).unwrap();
        bits.write(1, 1).unwrap();
        bits.write(0, if kind == 4 { 9 } else { 4 }).unwrap();
        let mut packet = bits.finish();
        let map = IndexMap::default();
        let done = to_v212(&packet, 1, u32::MAX, &map);
        assert!(done.notes.is_empty());
        assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, packet);
        packet.push(0xff);
        assert_eq!(
            to_v212(&packet, 1, u32::MAX, &map).notes,
            ["v212_trailing_update_bits"],
            "type {kind}"
        );
    }
}

#[test]
fn deployable_mine_transcodes_shooter_after_non_default_rate_pose_and_token() {
    let mut bits = replication::BitWriter::with_profile(retail());
    replication::UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 4,
        timestamp_ms: 42,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(42, 16).unwrap();
    for (value, width) in [(1, 1), (9, 16), (77, 16), (2, 8), (0xabcdef01, 32)] {
        bits.write(1, 1).unwrap();
        bits.write(value, width).unwrap();
    }
    bits.write(1, 1).unwrap();
    for part in [32, 64, 96] {
        if part == 64 {
            bits.write(0, 1).unwrap();
        }
        bits.write(part, 16).unwrap();
    }
    bits.write(1, 1).unwrap();
    for part in [0, 0, 0, 256] {
        bits.write(part, 11).unwrap();
    }
    bits.write(1, 1).unwrap();
    // A synthetic renumbered family makes the final handle translation observable.
    bits.write(0x0c80_0007, 32).unwrap();
    bits.write(0, 1).unwrap();
    let packet = bits.finish();
    let map = IndexMap::default();
    let done = to_v212(&packet, 1, u32::MAX, &map);
    assert!(done.notes.is_empty());
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 4);
    assert_eq!(b.read(17).unwrap(), 0x1002a);
    for (value, width) in [
        (1, 1),
        (9, 16),
        (77, 16),
        (2, 8),
        (0xabcdef01, 32),
        (32u64 << 33 | 64 << 16 | 96, 49),
        (256, 44),
        (0x0d80_0007, 32),
    ] {
        assert_eq!(b.read(1).unwrap(), 1);
        assert_eq!(b.read(width).unwrap(), value);
    }
    assert_eq!(b.read(1).unwrap(), 0);
    assert_eq!(to_v1(&done.bytes, 1, &map).unwrap().bytes, packet);
}
