use super::*;
use crate::protocol::{self, GameMessage};
use crate::wire_profile::WireProfileCatalog;

// Synthetic messages: invented identities, keys and values only.
fn dialect() -> Dialect {
    Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default())
}
fn forward(dialect: &Dialect, bytes: &[u8]) -> Vec<u8> {
    match dialect.inbound(bytes).unwrap() {
        Inbound::Forward(v1) => v1,
        other => panic!("{other:?}"),
    }
}
fn one(out: Outbound) -> Vec<u8> {
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    assert_eq!(out.messages.len(), 1);
    out.messages.into_iter().next().unwrap()
}
const PSID: [u8; 16] = [
    0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e, 0x8f, 0x90,
];

#[test]
fn config_defaults_and_bounds() {
    assert_eq!(LiveConfig::from_values(None), Ok(LiveConfig::default()));
    assert_eq!(
        LiveConfig::from_values(Some("0")),
        Ok(LiveConfig {
            squad_entries: 0,
            ..LiveConfig::default()
        })
    );
    assert_eq!(LiveConfig::from_values(Some("")), Ok(LiveConfig::default()));
    for bad in ["17", "x", "-1"] {
        assert_eq!(
            LiveConfig::from_values(Some(bad)),
            Err("invalid_v212_squad_entries")
        );
    }
}

#[test]
fn diagnostic_switches_parse_names_and_numbers() {
    let base = LiveConfig::default();
    assert_eq!(base.snapshot_types, (1 << 23) - 1);
    let config = base
        .with_diagnostics(Some("gamestate,character+objective 4"), Some("1"))
        .unwrap();
    assert_eq!(config.snapshot_type_numbers(), [3, 4, 8, 13]);
    assert!(config.hexdump);
    let all = base.with_diagnostics(Some(""), None).unwrap();
    assert_eq!(all, base);
    for bad in ["vehicle", "23", "x"] {
        assert_eq!(
            base.with_diagnostics(Some(bad), None),
            Err("invalid_v212_snapshot_types")
        );
    }
    assert_eq!(
        base.with_diagnostics(None, Some("yes")),
        Err("invalid_v212_hexdump")
    );
}

#[test]
fn a_212_claim_becomes_a_v1_claim_without_the_open_psid() {
    let d = dialect();
    let identity = [0x42; 36];
    let claim = first_match::ClaimReservation {
        np_identity: &identity,
        clan: b"CL",
        public_key: b"pk",
        private_key: b"vk",
        symmetric_key: b"sk",
        voice_port_available: true,
        console_open_psid: first_match::ConsoleOpenPsid::from_bytes(PSID),
    }
    .encode(d.opt_in)
    .unwrap();
    let v1 = forward(&d, &claim);
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let Ok(GameMessage::ClaimReservation(decoded)) = GameMessage::decode_with_profile(&v1, retail)
    else {
        panic!("not a v1 claim");
    };
    assert_eq!(decoded.np_identity, &identity[..]);
    assert_eq!(decoded.clan, b"CL");
    assert_eq!(decoded.local_ip, 0);
    assert_eq!(
        (
            decoded.public_key,
            decoded.private_key,
            decoded.symmetric_key
        ),
        (&b"pk"[..], &b"vk"[..], &b"sk"[..])
    );
    // No view of the identifier survives, aligned or shifted by the bool.
    let hex = protocol::encode_hex(&v1);
    for window in PSID.windows(3) {
        assert!(!hex.contains(&protocol::encode_hex(window)));
    }
    assert!(!hex.contains(&protocol::encode_hex(&claim[claim.len() - 8..])));
    // A v1.0-shaped claim is not a 2.12 claim.
    assert!(d.inbound(&v1).is_err());
}

#[test]
fn game_info_becomes_020c_then_the_reservation_response() {
    let d = dialect();
    let v1 = protocol::GameInfo {
        client_index: 3,
        level_name: "synthetic_level".into(),
        start_time_ms: 1234,
        attacking_faction: 1,
        defending_faction: 2,
        maximum_points: [100, 200],
        current_points: [90, 180],
        game_type: 1,
    }
    .encode_with_profile(WireProfileCatalog::embedded().profile(20231).unwrap())
    .unwrap();
    assert_eq!(&v1[..2], &[0x00, 0x05]);
    let out = d.with_vehicle_spawns(true).outbound(&v1);
    assert!(out.notes.is_empty());
    assert_eq!(out.messages.len(), 3);
    // ClockEndGameTime: the start plus the default 1200 s.
    let end: u32 = 1234 + 1_200_000;
    let mut clock = vec![0x02, 0x0e];
    clock.extend(end.to_be_bytes());
    assert_eq!(out.messages[2], clock);
    let none = Dialect::new(
        d.opt_in,
        LiveConfig::default().with_round_seconds(Some("0")).unwrap(),
    )
    .outbound(&v1);
    assert_eq!(none.messages.len(), 2);
    for bad in ["x", "86401", "-1"] {
        assert!(LiveConfig::default().with_round_seconds(Some(bad)).is_err());
    }
    let info = first_match::GameInfo::decode(d.opt_in, &out.messages[0]).unwrap();
    assert_eq!(
        info,
        first_match::GameInfo {
            level_name: "synthetic_level".into(),
            match_start_time_ms: 1234,
            match_end_time_ms: 0,
            team_factions: [1, 2, first_match::NO_FACTION],
            // Team 1's faction.
            asset_faction: 2,
            maximum_points: [100, 200, 0],
            current_points: [90, 180, 0],
            // v1.0 Acquisition (1) is 2.12 GameType128 (2).
            game_type: 2,
            has_vehicle_spawns: true,
        }
    );
    assert_eq!(out.messages[1], [0x00, 0x05, 0x00, 0x03]);
}

#[test]
fn game_info_renumbers_the_mode() {
    // Internal Escalation (4) is 2.12 GameType_96_Sabotage (1); values with
    // no 2.12 mode are refused instead of passed through.
    for (v1, v212) in [
        (0, Some(0)),
        (1, Some(2)),
        (2, Some(4)),
        (3, Some(5)),
        (4, Some(1)),
        (-1, None),
        (5, Some(3)),
        (6, None),
        (7, None),
    ] {
        assert_eq!(game_type_to_v212(v1), v212, "{v1}");
    }
    let d = dialect();
    let v1 = protocol::GameInfo {
        client_index: 0,
        level_name: "synthetic_level".into(),
        start_time_ms: 0,
        attacking_faction: 0,
        defending_faction: 2,
        maximum_points: [1800, 1000],
        current_points: [1800, 1000],
        game_type: 2,
    }
    .encode_with_profile(WireProfileCatalog::embedded().profile(20231).unwrap())
    .unwrap();
    let out = d.outbound(&v1);
    let info = first_match::GameInfo::decode(d.opt_in, &out.messages[0]).unwrap();
    // v1.0 Domination (2) is 2.12 GameType256 (4); its points pass unchanged.
    assert_eq!(info.game_type, 4);
    assert_eq!(info.maximum_points, [1800, 1000, 0]);
    // Sabotage (0) keeps the bytes it had before renumbering: the same GameInfo
    // with game type 0 as written directly.
    let sabotage = protocol::GameInfo {
        client_index: 0,
        level_name: "synthetic_level".into(),
        start_time_ms: 0,
        attacking_faction: 0,
        defending_faction: 2,
        maximum_points: [100, 200],
        current_points: [100, 200],
        game_type: 0,
    }
    .encode_with_profile(WireProfileCatalog::embedded().profile(20231).unwrap())
    .unwrap();
    let out = d.outbound(&sabotage);
    let direct = first_match::GameInfo::two_teams(
        "synthetic_level".into(),
        0,
        [0, 2],
        [100, 200],
        [100, 200],
        0,
    )
    .encode(d.opt_in)
    .unwrap();
    assert_eq!(out.messages[0], direct);
}

#[test]
fn interdiction_game_info_uses_native_mode_three_and_two_team_fields() {
    let d = dialect();
    let engine_info = protocol::GameInfo {
        client_index: 3,
        level_name: "synthetic_interdiction".into(),
        start_time_ms: 120,
        attacking_faction: 0,
        defending_faction: 2,
        maximum_points: [1000, 1000],
        current_points: [750, 900],
        game_type: 5,
    }
    .encode_with_profile(WireProfileCatalog::embedded().profile(20231).unwrap())
    .unwrap();
    let out = d.outbound(&engine_info);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let info = first_match::GameInfo::decode(d.opt_in, &out.messages[0]).unwrap();
    assert_eq!(info.game_type, 3);
    assert_eq!(info.team_factions, [0, 2, first_match::NO_FACTION]);
    assert_eq!(info.maximum_points, [1000, 1000, 0]);
    assert_eq!(info.current_points, [750, 900, 0]);
    assert_eq!(out.messages[1], [0, 5, 0, 3]);
}

#[test]
fn server_bodies_widen_their_team_and_stats() {
    let d = dialect();
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let score = protocol::ScoreChange {
        team: 1,
        points: -5,
        reason: protocol::ScoreChangeReason::Death,
    }
    .encode_with_profile(retail)
    .unwrap();
    let wire = one(d.outbound(&score));
    let mut b = BitIn::new(&wire);
    assert_eq!(b.read(16).unwrap(), 0x0219);
    assert_eq!(b.read(2).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), (-5i16) as u16 as u64);
    assert_eq!(b.read(3).unwrap(), 6);

    let end = protocol::EndOfGame {
        winning_team: 1,
        major_victory: true,
        end_time_ms: 0x0102_0304,
    }
    .encode_with_profile(retail)
    .unwrap();
    let wire = one(d.outbound(&end));
    let mut b = BitIn::new(&wire);
    assert_eq!(b.read(16).unwrap(), 0x020d);
    assert_eq!(b.read(2).unwrap(), 1);
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(32).unwrap(), 0x0102_0304);

    let stats = protocol::StatUpdate {
        character_index: 4,
        stats: vec![protocol::StatValue {
            stat: 2,
            value: 300,
        }],
    }
    .encode_with_profile(retail)
    .unwrap();
    let wire = one(d.outbound(&stats));
    assert_eq!(&wire[..2], &[0x02, 0x15]);
    // Same body, plus BattleExperienceRaw (3) = BattleExperience, then bit 0.
    let mut expected = stats[2..4].to_vec();
    expected.push(2);
    expected.extend_from_slice(&stats[5..]);
    expected.extend([0x03, 0xac, 0x02]);
    assert_eq!(&wire[2..wire.len() - 1], &expected[..]);
    assert_eq!(wire[wire.len() - 1], 0);
    first_match::CharacterStats::decode(d.opt_in, &wire).unwrap();

    // Death keeps its body under the new number.
    let death = [0x01, 0xff, 0, 1, 0, 2, 11, 0xff, 0xff, 0xff, 0xff, 0];
    let wire = one(d.outbound(&death));
    assert_eq!(&wire[..2], &[0x02, 0x0f]);
    assert_eq!(&wire[2..], &death[2..]);

    // The objective ack names the 2.12 objective handle.
    let ack = protocol::ObjectiveInteraction {
        target_object_id: 0x0c80_0009,
        kind: protocol::ObjectiveInteractionKind::Ack,
        actor_index: 1,
        trigger_index: 0,
    }
    .encode();
    let wire = one(d.outbound(&ack));
    assert_eq!(&wire[..6], &[0x03, 0xea, 0x0d, 0x80, 0x00, 0x09]);
}

#[test]
fn messages_without_a_212_form_are_dropped_and_noted() {
    let d = dialect();
    // v1.0 0x0256 (GameMvp) has no row; a server ProtocolInfo is never ours.
    for bytes in [
        &[0x02, 0x56, 0][..],
        &[0x00, 0x02, 0, 0, 0, 0, 0, 0, 0, 0][..],
        &[0x00][..],
    ] {
        let out = d.outbound(bytes);
        assert!(out.messages.is_empty());
        assert_eq!(out.notes.len(), 1);
    }
}

#[test]
fn client_messages_are_renumbered_with_their_handles() {
    let d = dialect();
    // Hit 0x0221 at an objective (2.12 type 13) → v1.0 0x020F, type 12.
    let mut hit = vec![0x02, 0x21, 1, 2, 3, 0, 0, 0, 9];
    hit.extend(0x0d80_0004u32.to_be_bytes());
    hit.extend([0u8; 26]);
    let v1 = forward(&d, &hit);
    let crate::protocol::GameMessage::Hit(decoded) = GameMessage::decode_with_profile(
        &v1,
        WireProfileCatalog::embedded().profile(20231).unwrap(),
    )
    .unwrap() else {
        panic!("not a hit")
    };
    assert_eq!(decoded.defender, 0x0c80_0004);
    assert_eq!(decoded.client_data, 9);

    // Repair drops its two vectors.
    let mut repair = vec![0x02, 0x2f];
    repair.extend(0x0e80_0001u32.to_be_bytes());
    repair.extend([0x3f; 24]);
    assert_eq!(forward(&d, &repair), [0x02, 0x1d, 0x0d, 0x80, 0x00, 0x01]);
    assert_eq!(
        d.inbound(&repair[..6]).unwrap_err(),
        "invalid_v212_repair_length"
    );
    // A repair on an objective (2.12 type 13) reaches the engine as a v1.0
    // objective (type 12), the hospital-objective repair route.
    let mut objective = vec![0x02, 0x2f];
    objective.extend(0x0d80_0030u32.to_be_bytes());
    objective.extend([0x3f; 24]);
    assert_eq!(
        forward(&d, &objective),
        [0x02, 0x1d, 0x0c, 0x80, 0x00, 0x30]
    );
    // A repair on an emplacement's Turret (type 21, slot 2e + b) repairs the
    // v1.0 emplacement e.
    let mut turret = vec![0x02, 0x2f];
    turret.extend(0x1580_0009u32.to_be_bytes());
    turret.extend([0x3f; 24]);
    assert_eq!(forward(&d, &turret), [0x02, 0x1d, 0x0d, 0x80, 0x00, 0x04]);

    // StaticResupply 0x021d names a 2.12 family-45 supply provider; the
    // engine's catalog lists v1.0 family 42.
    let profile = WireProfileCatalog::embedded().profile(20231).unwrap();
    for phase in [0u8, 1] {
        let mut resupply = vec![0x02, 0x1d, phase];
        resupply.extend(0x2d80_0012u32.to_be_bytes());
        let v1 = forward(&d, &resupply);
        assert_eq!(v1, [0x02, 0x0b, phase, 0x2a, 0x80, 0x00, 0x12]);
        let GameMessage::StaticResupply(request) =
            GameMessage::decode_with_profile(&v1, profile).unwrap()
        else {
            panic!("not a static resupply")
        };
        assert_eq!(request.target, 0x2a80_0012);
    }
    // A 2.12 family-42 ID is not a supply provider in 2.12: refused, not
    // passed to the engine as one.
    assert_eq!(
        d.inbound(&[0x02, 0x1d, 0, 0x2a, 0x80, 0x00, 0x12])
            .unwrap_err(),
        "v212_handle_family_without_v1"
    );
    // A tagged spawn point (2.12 family 39) reaches the engine as family 35.
    assert_eq!(
        forward(&d, &[0x02, 0x17, 0x27, 0x80, 0x00, 0x04]),
        [0x02, 0x06, 0x23, 0x80, 0x00, 0x04]
    );

    // Tag, objective interaction, heal and simple bodies.
    assert_eq!(
        forward(&d, &[0x02, 0x17, 0x0d, 0x80, 0x00, 0x02]),
        [0x02, 0x06, 0x0c, 0x80, 0x00, 0x02]
    );
    assert_eq!(
        forward(&d, &[0x02, 0x17, 0xff, 0xff, 0xff, 0xff]),
        [0x02, 0x06, 0xff, 0xff, 0xff, 0xff]
    );
    assert_eq!(
        forward(&d, &[0x03, 0xea, 0x0d, 0x80, 0x00, 0x03, 0, 0, 1, 0]),
        [0x03, 0xea, 0x0c, 0x80, 0x00, 0x03, 0, 0, 1, 0]
    );
    assert_eq!(
        forward(&d, &[0x02, 0x2d, 0, 1, 0x03, 0x80, 0, 7, 2]),
        [0x02, 0x1b, 0, 1, 0x03, 0x80, 0, 7, 2]
    );
    assert_eq!(forward(&d, &[0x02, 0x6a, 0x02]), [0x02, 0x52, 0x02]);
    assert_eq!(forward(&d, &[0x02, 0x23]), [0x02, 0x11]);
    for same in [
        &[0x00, 0x06, 0x80][..],
        &[0x00, 0x07][..],
        &[0x00, 0x0b, 0, 0, 0, 5][..],
    ] {
        assert_eq!(forward(&d, same), same);
    }

    // A tag on a Deployable has no v1.0 meaning.
    assert_eq!(
        d.inbound(&[0x02, 0x17, 0x07, 0x80, 0x00, 0x02]),
        Err("v212_handle_type_without_v1")
    );
    // The frago and unknown numbers are ignored, the ambiguous length refused.
    assert_eq!(
        d.inbound(&[0x02, 0x17, 0, 0, 0, 1, 0, 2]),
        Ok(Inbound::Ignore("v212_client_message_without_v1"))
    );
    assert_eq!(
        d.inbound(&[0x02, 0x57, 0]),
        Ok(Inbound::Ignore("v212_unmapped_client_message"))
    );
    assert_eq!(
        d.inbound(&[0x02, 0x17, 0, 0]),
        Err("ambiguous_1793_tag_frago_length")
    );
}

#[test]
fn fire_grenade_handles_are_renumbered_in_place() {
    let d = dialect();
    let mut b = BitOut::new();
    b.write(0x0222, 16).unwrap();
    for _ in 0..10 {
        b.write(0, 32).unwrap();
    }
    b.write(5, 8).unwrap();
    b.write(511, 10).unwrap();
    b.write(0x0d80_0002, 32).unwrap();
    b.write(0x0380_0001, 32).unwrap();
    b.write(1, 16).unwrap();
    b.write(2, 16).unwrap();
    b.write(0, 6).unwrap();
    let wire = b.finish();
    assert_eq!(wire.len(), 57);
    let v1 = forward(&d, &wire);
    let crate::protocol::GameMessage::FireGrenade(grenade) = GameMessage::decode_with_profile(
        &v1,
        WireProfileCatalog::embedded().profile(20231).unwrap(),
    )
    .unwrap() else {
        panic!("not a grenade")
    };
    assert_eq!(grenade.target_id, 0x0c80_0002);
    assert_eq!(grenade.shooter_id, 0x0380_0001);
    assert_eq!(grenade.projectile_index, 2);
}

#[test]
fn correction_acks_renumber_types_and_fields() {
    let d = dialect();
    // Character field 16 (2.12 InventoryArray) and the 2.12-only bool at 15.
    let mut wire = vec![0x00, 0x09, 2];
    for field in [16u8, 15] {
        wire.extend(7u32.to_be_bytes());
        wire.extend(8u32.to_be_bytes());
        wire.extend([3, 0, 5, field]);
    }
    let v1 = forward(&d, &wire);
    assert_eq!(v1[2], 1);
    assert_eq!(&v1[3..], &[0, 0, 0, 7, 0, 0, 0, 8, 3, 0, 5, 15]);
    // And back out, with GameState 7 → 8 and its flags 9 → 11.
    let mut server = vec![0x00, 0x09, 1];
    server.extend([0, 0, 0, 1, 0, 0, 0, 2, 7, 0, 0, 9]);
    let out = one(d.outbound(&server));
    assert_eq!(&out[3..], &[0, 0, 0, 1, 0, 0, 0, 2, 8, 0, 0, 11]);
}

#[test]
fn index_maps_reach_message_bodies() {
    let config = LiveConfig::default()
        .with_index_maps(Some("16=40"), Some("7=300"))
        .unwrap();
    let d = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config);
    // A 2.12 tag of objective 300 is v1.0 objective 7.
    assert_eq!(
        forward(&d, &[0x02, 0x17, 0x0d, 0x80, 0x01, 0x2c]),
        [0x02, 0x06, 0x0c, 0x80, 0x00, 0x07]
    );
    // ChangePlayerSquad 40 is v1.0 squad 16.
    assert_eq!(forward(&d, &[0x02, 0x13, 40]), [0x02, 0x02, 16]);
    // The objective ack goes out under the 2.12 index.
    let ack = protocol::ObjectiveInteraction {
        target_object_id: 0x0c80_0007,
        kind: protocol::ObjectiveInteractionKind::Ack,
        actor_index: 1,
        trigger_index: 0,
    }
    .encode();
    assert_eq!(
        &one(d.outbound(&ack))[..6],
        &[0x03, 0xea, 0x0d, 0x80, 0x01, 0x2c]
    );
}

#[test]
fn command_abilities_are_renumbered_with_their_squad_and_target() {
    use crate::active_abilities::Ability::{self, *};
    let config = LiveConfig::default()
        .with_index_maps(Some("16=40"), Option::None)
        .unwrap();
    let d = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config);
    let message = |ability: u16| {
        let mut bytes = vec![0x02, 0x60, 0, 40];
        bytes.extend(ability.to_be_bytes());
        for value in [1.5_f32, 2.5, 3.5] {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend([0; 4]);
        bytes.extend(0x0d80_0004u32.to_be_bytes());
        bytes
    };
    let parsed = |ability: u16| {
        crate::active_abilities::CommandRequest::parse(&forward(&d, &message(ability)))
    };
    let order: [Ability; 9] = [
        None,
        ClusterBomb,
        MortarBarrage,
        PrecisionStrike,
        Sensor,
        ReconUav,
        GasBombardment,
        StrafingRun,
        GuidedArtillery,
    ];
    for (code, ability) in order.into_iter().enumerate() {
        let request = parsed(code as u16).unwrap();
        assert_eq!(request.ability, ability);
        assert_eq!(request.squad_index, 16);
        assert_eq!(request.position, [1.5, 2.5, 3.5]);
        assert_eq!(request.target_id, 0x0c80_0004);
        assert_eq!(usize::from(ability.v212_code()), code);
    }
    assert_eq!(parsed(9), Err("unknown_command_ability"));
}

#[test]
fn game_state_flags_parse_decimal_and_hex() {
    let base = LiveConfig::default();
    assert_eq!(base.game_state_flags, None);
    assert_eq!(
        base.with_game_state_flags(Some("1"))
            .unwrap()
            .game_state_flags,
        Some(1)
    );
    assert_eq!(
        base.with_game_state_flags(Some("0xFF"))
            .unwrap()
            .game_state_flags,
        Some(255)
    );
    assert_eq!(
        base.with_game_state_flags(Some(""))
            .unwrap()
            .game_state_flags,
        None
    );
    for bad in ["256", "0x1ff", "x"] {
        assert_eq!(
            base.with_game_state_flags(Some(bad)),
            Err("invalid_v212_gamestate_flags")
        );
    }
}

#[test]
fn field_filters_and_dropped_messages_bisect_without_rebuilds() {
    let config = LiveConfig::default()
        .with_bisect(Some("character:0,1,3; 9:0"), Some("0215, 0x03ea"))
        .unwrap();
    assert_eq!(config.fields.describe(), "3:0,1,3;9:0");
    assert_eq!(config.dropped_messages(), ["0x0215", "0x03ea"]);
    let d = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config);
    // Character fields 16, 19 and 21 of the snapshot are sent as unchanged.
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let snapshot = crate::replication::PlayerAndSquad {
        sequence: 1,
        timestamp_ms: 1,
        player: crate::replication::CharacterCreation {
            object_index: 0,
            owner_index: 0,
            info: crate::replication::CharacterInfo {
                team: 0,
                faction: 0,
                character_class: 21,
                name: "S".into(),
                client_index: 0,
                squad_index: 0,
                account_id: 1,
                np_identity: [0; 36],
            },
            mag_info: crate::replication::MagCharacterInfo {
                nominations: 0,
                level: 1,
                leadership_level: 0,
                skill_specialty: 0,
                head_id: 0,
                voice_id: 0,
            },
            skills: Some([1, 0, 0, 0, 0]),
        },
        squad: crate::replication::SquadCreation {
            object_index: 0,
            owner_index: 0x105,
            members: [0, 65535, 65535, 65535, 65535, 65535, 65535, 65535],
            leader_index: 0,
        },
    }
    .encode_with_profile(retail)
    .unwrap();
    let out = d.outbound(&snapshot);
    assert!(
        out.notes.contains(&"v212_field_filtered"),
        "{:?}",
        out.notes
    );
    let full = Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default())
        .outbound(&snapshot);
    assert!(out.messages[0].len() < full.messages[0].len());
    // A dropped message ID never goes out.
    let stats = protocol::StatUpdate {
        character_index: 0,
        stats: vec![protocol::StatValue { stat: 2, value: 1 }],
    }
    .encode_with_profile(retail)
    .unwrap();
    let out = d.outbound(&stats);
    assert!(out.messages.is_empty());
    assert_eq!(out.notes, ["v212_message_dropped_by_config"]);
    for (fields, drops) in [
        (Some("vehicle:1"), None),
        (Some("3:x"), None),
        (Some("3"), None),
        (None, Some("zz")),
    ] {
        assert!(LiveConfig::default().with_bisect(fields, drops).is_err());
    }
}

#[test]
fn deferred_types_split_from_the_rest_of_an_update() {
    let config = LiveConfig::default()
        .with_defer_types(Some("objective"))
        .unwrap();
    assert_eq!(config.defer_type_numbers(), [13]);
    let d = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config);
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let objectives = crate::replication::ObjectiveStateSnapshot {
        sequence: 3,
        timestamp_ms: 3,
        objectives: vec![crate::replication::ObjectiveStateDelta {
            object_index: 0,
            state_actor: crate::replication::ObjectiveStateActor {
                state: crate::replication::ObjectiveState::Deactivated,
                change_time_ms: 1,
                actor_index: 0xffff,
            },
        }],
    }
    .encode_with_profile(retail)
    .unwrap();
    // An update of objectives alone waits whole.
    let out = d.outbound(&objectives);
    assert!(out.messages.is_empty());
    assert_eq!(out.deferred.len(), 1);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    // Without the switch it goes out at once.
    let plain = Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    assert_eq!(plain.outbound(&objectives).messages, out.deferred);
    assert!(
        LiveConfig::default()
            .with_defer_types(Some("vehicle"))
            .is_err()
    );
}

#[test]
fn stat_ids_follow_the_212_table() {
    for (v1, v212) in [
        (0x00, 0x00),
        (0x02, 0x02),
        (0x03, 0x04),
        (0x06, 0x07),
        (0x07, 0x09),
        (0x09, 0x0b),
        (0x0a, 0x0e),
        (0x0c, 0x10),
        (0x0d, 0x11),
        (0x0f, 0x13),
        (0x12, 0x16),
        (0x13, 0x18),
        (0x14, 0x19),
        (0x15, 0x1b),
        (0x27, 0x2d),
        (0x78, 0x7e),
    ] {
        assert_eq!(stat_to_v212(v1), Some(v212), "{v1:#04x}");
    }
    assert_eq!(stat_to_v212(0x79), None);
    let d = dialect();
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let stats = protocol::StatUpdate {
        character_index: 2,
        stats: vec![
            protocol::StatValue {
                stat: 2,
                value: 300,
            },
            protocol::StatValue {
                stat: 0x0c,
                value: 1,
            },
            protocol::StatValue {
                stat: 0x79,
                value: 4,
            },
        ],
    }
    .encode_with_profile(retail)
    .unwrap();
    let out = d.outbound(&stats);
    assert_eq!(out.notes, ["v212_stat_without_212_id"]);
    // 0215, index 2: BattleExperience 300, Deaths 1, BattleExperienceRaw 300, bit 0.
    assert_eq!(
        out.messages[0],
        [
            0x02, 0x15, 0x00, 0x02, 3, 0x02, 0xac, 0x02, 0x10, 0x01, 0x03, 0xac, 0x02, 0x00
        ]
    );
    // The full sheet is the same row with the trailing bit set.
    let sheet = d.final_sheet(&stats);
    assert_eq!(sheet.notes, ["v212_stat_without_212_id"]);
    assert_eq!(sheet.messages.len(), 1);
    let (bit, row) = out.messages[0].split_last().unwrap();
    assert_eq!(*bit, 0x00);
    assert_eq!(sheet.messages[0].split_last().unwrap(), (&0x80, row));
    assert_eq!(
        d.final_sheet(&[0x02, 0x05]).notes,
        ["v212_final_sheet_without_stats"]
    );
}

#[test]
fn stat_sheets_carry_the_registered_212_numbers() {
    let numbers: std::collections::BTreeSet<_> = (0..=137).map(stat_wire_number).collect();
    assert_eq!(numbers, (0..=137).collect());
    for (key, number) in [
        (70, 70),
        (71, 113),
        (87, 129),
        (88, 71),
        (104, 87),
        (129, 112),
        (130, 130),
        (137, 137),
    ] {
        assert_eq!(stat_wire_number(key), number, "{key}");
    }

    // Rifle kills 2, seconds played 300, first place 1, supply line strikes 4
    // and Escalation objectives 5 by their engine IDs, in the order written.
    let d = dialect();
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let stats = protocol::StatUpdate {
        character_index: 2,
        stats: [(65, 2), (82, 300), (98, 1), (120, 4), (132, 5)]
            .map(|(stat, value)| protocol::StatValue { stat, value })
            .to_vec(),
    }
    .encode_with_profile(retail)
    .unwrap();
    for wire in [
        &d.outbound(&stats).messages[0],
        &d.final_sheet(&stats).messages[0],
    ] {
        let sheet = first_match::CharacterStats::decode(d.opt_in, wire).unwrap();
        assert_eq!(
            sheet
                .stats
                .iter()
                .map(|s| (s.stat, s.value))
                .collect::<Vec<_>>(),
            [(113, 2), (71, 300), (87, 1), (109, 4), (132, 5)]
        );
    }
}

#[test]
fn state_actor_extra_members_are_configurable() {
    assert_eq!(LiveConfig::default().indices.state_extra(), None);
    let config = LiveConfig::default()
        .with_state_actor_extra(Some("defender, 7"))
        .unwrap();
    assert_eq!(config.indices.state_extra(), Some([1, 7]));
    for bad in ["1", "x,1", "1,300"] {
        assert!(
            LiveConfig::default()
                .with_state_actor_extra(Some(bad))
                .is_err()
        );
    }
    let d = Dialect::new(OptIn::from_value(Some("1")).unwrap(), config);
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let objectives = crate::replication::ObjectiveStateSnapshot {
        sequence: 3,
        timestamp_ms: 3,
        objectives: vec![crate::replication::ObjectiveStateDelta {
            object_index: 0,
            state_actor: crate::replication::ObjectiveStateActor {
                state: crate::replication::ObjectiveState::Deactivated,
                change_time_ms: 1,
                actor_index: 0xffff,
            },
        }],
    }
    .encode_with_profile(retail)
    .unwrap();
    let out = d.outbound(&objectives);
    let mut b = BitIn::new(&out.messages[0]);
    // Header, present, index, fields 0 and 1 unchanged, field 2 changed.
    b.read(16 + 32).unwrap();
    b.read(32 + 16).unwrap();
    b.read(23 + 32).unwrap();
    b.read(1 + 16 + 3).unwrap();
    b.read(8 + 32 + 16).unwrap();
    assert_eq!(b.read(8).unwrap(), 1);
    assert_eq!(b.read(8).unwrap(), 7);
}

#[test]
fn a_multi_byte_total_experience_is_leb128_in_the_final_sheet() {
    let d = dialect();
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let row = protocol::StatUpdate {
        character_index: 0,
        stats: vec![protocol::StatValue {
            stat: 1,
            value: 111_829,
        }],
    }
    .encode_with_profile(retail)
    .unwrap();
    // 111829 = 0x1B4D5: low seven bits first, 0x80 marks more.
    assert_eq!(
        d.final_sheet(&row).messages[0],
        [0x02, 0x15, 0x00, 0x00, 1, 0x01, 0xd5, 0xe9, 0x06, 0x80]
    );
    let first_match::CharacterStats { stats, .. } =
        first_match::CharacterStats::decode(d.opt_in, &d.outbound(&row).messages[0]).unwrap();
    assert_eq!(stats[0].value, 111_829);
}

fn many_objectives(count: u16) -> Vec<u8> {
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    crate::replication::ObjectiveControlSnapshot {
        sequence: 7,
        timestamp_ms: 9,
        objectives: (0..count)
            .map(|object_index| crate::replication::ObjectiveControlDelta {
                object_index,
                state_actor: crate::replication::ObjectiveStateActor {
                    state: crate::replication::ObjectiveState::Deactivated,
                    change_time_ms: 0x0102_0304,
                    actor_index: 0xffff,
                },
                expiration_time_ms: 0x1111_2222,
                deactivation_time_ms: 0x3333_4444,
                health_percent: 100,
            })
            .collect(),
    }
    .encode_with_profile(retail)
    .unwrap()
}

fn objective_indices(v1: &[u8]) -> Vec<u16> {
    let retail = WireProfileCatalog::embedded().profile(20231).unwrap();
    let update = crate::replication::ObjectUpdate::decode_with_profile(v1, retail).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 12);
    // Walk the v1.0 objective list: {present, index, 11 fields}.
    let mut indices = Vec::new();
    let mut b = BitIn::new(v1);
    for width in [16, 32, 32, 16, 20, 32] {
        b.read(width).unwrap();
    }
    while b.read(1).unwrap() == 1 {
        let index = b.read(16).unwrap() as u16;
        indices.push(index);
        // Fields 0..10 of a control delta: changed bit + payload.
        for width in [1usize, 16, 56, 32, 32, 1, 8, 8, 32, 32, 32] {
            if b.read(1).unwrap() == 1 {
                for chunk in [width.min(32), width.saturating_sub(32)] {
                    b.read(chunk).unwrap();
                }
            }
        }
    }
    indices
}

#[test]
fn an_update_too_long_for_212_is_split_at_object_boundaries() {
    let d = dialect();
    let v1 = many_objectives(70);
    assert!(
        v1.len() <= 1397,
        "the engine update fits v1.0: {}",
        v1.len()
    );
    let out = d.outbound(&v1);
    assert!(out.notes.contains(&"v212_update_split"), "{:?}", out.notes);
    assert!(
        !out.notes.contains(&"v212_update_too_long"),
        "{:?}",
        out.notes
    );
    assert!(out.messages.len() >= 2);
    let mut seen = Vec::new();
    for part in &out.messages {
        assert!(part.len() <= 1397);
        // Every part keeps the engine's sequence (the engine renumbers) and
        // transcodes back to a v1.0 objective update.
        assert_eq!(super::update_sequences(part).unwrap(), (7, 0));
        let back = forward(&d, part);
        seen.extend(objective_indices(&back));
    }
    assert_eq!(seen, (0..70).collect::<Vec<_>>());
    // An update that fits is unchanged.
    let small = many_objectives(40);
    assert_eq!(d.outbound(&small).messages.len(), 1);
    assert!(d.outbound(&small).notes.is_empty());
}

#[test]
fn split_parts_take_consecutive_sequences_and_naks_map_back() {
    let mut map = super::SequenceMap::default();
    assert!(map.is_identity());
    assert_eq!(map.outbound(5, 1), 5);
    assert_eq!(map.inbound(5), 5);
    // Engine update 6 goes out as three parts: 6, 7, 8; later updates move up.
    assert_eq!(map.outbound(6, 3), 6);
    assert!(!map.is_identity());
    assert_eq!(map.outbound(7, 1), 9);
    assert_eq!(map.outbound(8, 2), 10);
    assert_eq!(map.outbound(9, 1), 12);
    // A resend keeps its first number; earlier updates keep theirs.
    assert_eq!(map.outbound(6, 3), 6);
    assert_eq!(map.outbound(5, 1), 5);
    assert_eq!(map.outbound(7, 1), 9);
    // NAKs name 2.12 sequences: a part names its engine update.
    for (v212, v1) in [
        (5, 5),
        (6, 6),
        (7, 6),
        (8, 6),
        (9, 7),
        (10, 8),
        (11, 8),
        (12, 9),
        (20, 17),
    ] {
        assert_eq!(map.inbound(v212), v1, "{v212}");
    }
    let mut update = vec![0x00, 0x08, 0, 0, 0, 1, 0, 0, 0, 7, 0xaa];
    super::set_update_sequence(&mut update, 0x0102_0304);
    super::set_update_nak(&mut update, 9);
    assert_eq!(super::update_sequences(&update), Some((0x0102_0304, 9)));
    let mut ack = vec![0x00, 0x09, 1, 0, 0, 0, 10, 0, 0, 0, 4, 3, 0, 1, 2];
    super::map_correction_ack_server_sequences(&mut ack, |s| map.inbound(s));
    assert_eq!(&ack[3..7], &8u32.to_be_bytes());
    assert_eq!(&ack[7..11], &4u32.to_be_bytes());
}

/// Ground vehicles reach the engine as `0x0100_0000 | index` in the messages
/// whose checks match that form (repair, collision, seats), flagged by the
/// client or not; a Turret names its parent vehicle.
#[test]
fn ground_vehicle_ids_reach_the_engine_in_its_form() {
    let d = dialect();
    let repair = |target: u32| {
        let mut bytes = vec![0x02, 0x2f];
        bytes.extend(target.to_be_bytes());
        bytes.extend([0x3f; 24]);
        forward(&d, &bytes)[2..].to_vec()
    };
    for target in [0x0100_0004, 0x0180_0004, 0x1580_0024, 0x1500_0024] {
        assert_eq!(repair(target), 0x0100_0004u32.to_be_bytes(), "{target:#x}");
    }
    // A ground vehicle's second turret (slot 64 + g).
    assert_eq!(repair(0x1580_0043), 0x0100_0003u32.to_be_bytes());
    // Emplacement Turrets keep the packed emplacement handle.
    assert_eq!(repair(0x1580_0009), 0x0d80_0004u32.to_be_bytes());
    assert_eq!(
        d.inbound(&{
            let mut bytes = vec![0x02, 0x2f];
            bytes.extend(0x1580_0048u32.to_be_bytes());
            bytes.extend([0x3f; 24]);
            bytes
        }),
        Err("v212_handle_type_without_v1"),
        "a slot past 71 has no vehicle"
    );

    // MountSeat / DisMountSeat: the vehicle, then the seat and character.
    for (v212, v1) in [([0x02, 0x28], [0x02, 0x16]), ([0x02, 0x29], [0x02, 0x17])] {
        for vehicle in [0x0100_0005u32, 0x0180_0005] {
            let mut bytes = v212.to_vec();
            bytes.extend(vehicle.to_be_bytes());
            bytes.extend(1u32.to_be_bytes());
            bytes.extend(0x0380_0002u32.to_be_bytes());
            let mut expected = v1.to_vec();
            expected.extend(0x0100_0005u32.to_be_bytes());
            expected.extend(1u32.to_be_bytes());
            expected.extend(0x0380_0002u32.to_be_bytes());
            assert_eq!(forward(&d, &bytes), expected);
        }
    }

    // VehicleReport: kind, the vehicle, the character it hit.
    for vehicle in [0x0100_0006u32, 0x0180_0006] {
        let mut bytes = vec![0x02, 0x1f, 0];
        bytes.extend(vehicle.to_be_bytes());
        bytes.extend(0x0380_0001u32.to_be_bytes());
        let mut expected = vec![0x02, 0x0d, 0];
        expected.extend(0x0100_0006u32.to_be_bytes());
        expected.extend(0x0380_0001u32.to_be_bytes());
        assert_eq!(forward(&d, &bytes), expected);
    }

    // A Hit on a ground vehicle's Turret hits the vehicle.
    let mut hit = vec![0x02, 0x21, 1, 2, 3, 0, 0, 0, 9];
    hit.extend(0x1580_0021u32.to_be_bytes());
    hit.extend([0u8; 26]);
    assert_eq!(forward(&d, &hit)[9..13], 0x0100_0001u32.to_be_bytes());
}

/// The `MAG_GAMEPLAY_V212_DEV_*` levers are off unless set and refuse bad
/// values.
#[test]
fn dev_levers_parse() {
    assert_eq!(LiveConfig::default().dev, DevLevers::default());
    let dev = DevLevers::parse(Some("1.5"), Some(" 20 "), Some("0x10@1,-0.5,2")).unwrap();
    assert_eq!(dev.acq_capture_ms, Some(1500));
    assert_eq!(dev.acq_auto_deliver_ms, Some(20_000));
    let point = dev.spawn_point.unwrap();
    assert_eq!((point.token, point.offset_cm), (16, [100, -50, 200]));
    assert_eq!(point.describe(), "16@1,-0.5,2");
    let plain = DevLevers::parse(None, Some("0"), Some("1496454278")).unwrap();
    assert_eq!(plain.acq_capture_ms, None);
    assert_eq!(plain.acq_auto_deliver_ms, Some(0));
    assert_eq!(plain.spawn_point.unwrap().offset_cm, [0; 3]);
    assert_eq!(
        DevLevers::parse(Some(""), Some(" "), Some("")),
        Ok(DevLevers::default())
    );
    for (capture, deliver, point) in [
        (Some("0"), None, None),
        (Some("-1"), None, None),
        (None, Some("x"), None),
        (None, None, Some("0")),
        (None, None, Some("12@1,2")),
        (None, None, Some("12@1,2,500")),
    ] {
        assert!(DevLevers::parse(capture, deliver, point).is_err());
    }
}

/// `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD` is off unless set and takes up to
/// three `team:objective` pairs.
#[test]
fn the_escalation_prehold_lever_parses() {
    assert!(LiveConfig::default().dev.escalation_prehold.is_empty());
    assert_eq!(
        LiveConfig::default().dev.escalation_prehold.describe(),
        None
    );
    let config = LiveConfig::default()
        .with_dev_escalation_prehold(Some(" 2:1, 0:2 "))
        .unwrap()
        .with_dev_levers(Some("1"), None, None)
        .unwrap();
    let prehold = config.dev.escalation_prehold;
    assert_eq!(prehold.holds().collect::<Vec<_>>(), [(2, 1), (0, 2)]);
    assert_eq!(prehold.describe().as_deref(), Some("2:1,0:2"));
    assert_eq!(config.dev.acq_capture_ms, Some(1000));
    assert!(DevPrehold::parse(Some("")).unwrap().is_empty());
    for bad in [
        "2",
        "3:1",
        "2:x",
        "2:128",
        "0:1,1:1",
        "0:0,0:1,0:2,0:3",
        "2:1,",
    ] {
        assert_eq!(
            LiveConfig::default()
                .with_dev_escalation_prehold(Some(bad))
                .err(),
            Some("invalid_v212_dev_esc_prehold"),
            "{bad}"
        );
    }
}

/// `MAG_GAMEPLAY_V212_DEV_SQUAD` is off unless set and takes distinct squad
/// indexes below 48, in order of preference.
#[test]
fn the_squad_lever_parses() {
    let squads = |value| LiveConfig::default().with_dev_squads(value);
    for off in [None, Some(""), Some(" ")] {
        assert_eq!(squads(off).unwrap().dev, DevLevers::default());
    }
    assert_eq!(DevLevers::default().squads.describe(), None);
    let config = squads(Some(" 2, 18,0,47 "))
        .unwrap()
        .with_dev_levers(Some("1"), None, None)
        .unwrap();
    assert_eq!(config.dev.squads.describe(), Some(vec![2, 18, 0, 47]));
    let all = (0..48).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    assert_eq!(squads(Some(&all)).unwrap().dev.squads.indexes().count(), 48);
    for bad in ["48", "-1", "x", "2,", "2,2", "2;3"] {
        assert_eq!(squads(Some(bad)).err(), Some("invalid_v212_dev_squad"));
    }
}

/// `MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK` is off unless set to 1.
#[test]
fn the_forced_bunker_exit_fallback_is_off_unless_set() {
    let force = |value| LiveConfig::default().with_dev_force_bunker_exit_fallback(value);
    assert!(!LiveConfig::default().dev.force_bunker_exit_fallback);
    for off in [None, Some(""), Some("0"), Some(" 0 ")] {
        assert!(
            !force(off).unwrap().dev.force_bunker_exit_fallback,
            "{off:?}"
        );
    }
    assert!(force(Some("1")).unwrap().dev.force_bunker_exit_fallback);
    for bad in ["2", "yes", "on", "-1"] {
        assert_eq!(
            force(Some(bad)).err(),
            Some("invalid_v212_dev_force_bunker_exit_fallback")
        );
    }
}

#[test]
fn vehicle_wave_deadlines_are_on_unless_switched_off() {
    assert!(LiveConfig::default().vehicle_wave_deadlines);
    let on = LiveConfig::default()
        .with_vehicle_wave_deadlines(Some("1"))
        .unwrap();
    assert!(on.vehicle_wave_deadlines);
    let off = LiveConfig::default()
        .with_vehicle_wave_deadlines(Some("0"))
        .unwrap();
    assert!(!off.vehicle_wave_deadlines);
    assert_eq!(
        LiveConfig::default()
            .with_vehicle_wave_deadlines(Some("2"))
            .err(),
        Some("invalid_v212_vehicle_wave_deadlines")
    );
}

#[test]
fn the_kill_box_is_on_unless_switched_off() {
    assert!(LiveConfig::default().kill_box);
    let kill_box = |value| {
        LiveConfig::default()
            .with_kill_box(value)
            .map(|config| config.kill_box)
    };
    assert_eq!(kill_box(None), Ok(true));
    assert_eq!(kill_box(Some("1")), Ok(true));
    assert_eq!(kill_box(Some("0")), Ok(false));
    assert_eq!(kill_box(Some("off")), Err("invalid_v212_kill_box"));
}

#[test]
fn the_map_border_judges_humans_unless_told_otherwise() {
    assert_eq!(LiveConfig::default().map_border, MapBorderRule::Humans);
    let rule = |value| {
        LiveConfig::default()
            .with_map_border(value)
            .map(|config| config.map_border)
    };
    assert_eq!(rule(None), Ok(MapBorderRule::Humans));
    assert_eq!(rule(Some("1")), Ok(MapBorderRule::Humans));
    assert_eq!(rule(Some("all")), Ok(MapBorderRule::Everyone));
    assert_eq!(rule(Some("0")), Ok(MapBorderRule::Off));
    assert_eq!(rule(Some("bots")), Err("invalid_v212_map_border"));
}

#[test]
fn the_defer_delay_is_bounded() {
    let config = LiveConfig::default();
    assert!(config.defer_delay.is_zero());
    assert_eq!(
        config.with_defer_delay(Some("4000")).unwrap().defer_delay,
        std::time::Duration::from_millis(4000)
    );
    assert_eq!(
        config.with_defer_delay(Some("120001")).err(),
        Some("invalid_v212_defer_delay")
    );
}

#[test]
fn the_team_damage_scale_keeps_the_mode_default_unless_set_and_is_bounded() {
    assert_eq!(LiveConfig::default().team_damage_scale, None);
    let scale = |value| {
        LiveConfig::default()
            .with_team_damage_scale(value)
            .unwrap()
            .team_damage_scale
            .map(|scale| scale.get())
    };
    for (value, expected) in [
        (None, None),
        (Some(""), None),
        (Some(" "), None),
        (Some("0"), Some(0.0)),
        (Some("0.5"), Some(0.5)),
        (Some("1"), Some(1.0)),
    ] {
        assert_eq!(scale(value), expected, "{value:?}");
    }
    for bad in ["-0.01", "1.01", "NaN", "inf", "half"] {
        assert_eq!(
            LiveConfig::default()
                .with_team_damage_scale(Some(bad))
                .err(),
            Some("invalid_v212_team_damage_scale"),
            "{bad}"
        );
    }
}

#[test]
fn the_order_hold_is_off_by_default_and_bounded() {
    assert!(LiveConfig::default().order_hold.is_zero());
    assert_eq!(
        LiveConfig::default()
            .with_order_hold(Some("4000"))
            .unwrap()
            .order_hold,
        std::time::Duration::from_millis(4000)
    );
    assert_eq!(
        LiveConfig::default().with_order_hold(Some("60001")).err(),
        Some("invalid_v212_order_hold")
    );
}

#[test]
fn bot_crew_starts_are_on_unless_switched_off() {
    assert!(LiveConfig::default().bot_crew_starts);
    let starts = |value| {
        LiveConfig::default()
            .with_bot_crew_starts(value)
            .map(|config| config.bot_crew_starts)
    };
    assert_eq!(starts(None), Ok(true));
    assert_eq!(starts(Some("1")), Ok(true));
    assert_eq!(starts(Some("0")), Ok(false));
    for bad in ["off", "2", "turrets", "01"] {
        assert_eq!(starts(Some(bad)), Err("invalid_v212_bot_crew_starts"));
    }
}

#[test]
fn bot_apc_starts_are_on_unless_switched_off() {
    assert!(LiveConfig::default().bot_apc_starts);
    let starts = |value| {
        LiveConfig::default()
            .with_bot_apc_starts(value)
            .map(|config| config.bot_apc_starts)
    };
    assert_eq!(starts(None), Ok(true));
    assert_eq!(starts(Some("1")), Ok(true));
    assert_eq!(starts(Some("0")), Ok(false));
    for bad in ["off", "2", "apcs", "01"] {
        assert_eq!(starts(Some(bad)), Err("invalid_v212_bot_apc_starts"));
    }
}

#[test]
fn the_vehicle_follow_interval_is_150_ms_unless_set() {
    let follow = |value| {
        LiveConfig::default()
            .with_vehicle_follow(value)
            .map(|config| config.vehicle_follow_ms)
    };
    assert_eq!(LiveConfig::default().vehicle_follow_ms, 150);
    for (value, ms) in [
        (None, 150),
        (Some(""), 150),
        (Some(" "), 150),
        (Some("0"), 0),
        (Some("1"), 1),
        (Some(" 300 "), 300),
        (Some("65535"), 65535),
    ] {
        assert_eq!(follow(value), Ok(ms), "{value:?}");
    }
    for bad in ["65536", "-1", "+5", "1.5", "150ms", "0x96", "off"] {
        assert_eq!(follow(Some(bad)), Err("invalid_v212_vehicle_follow"));
    }
}

#[test]
fn the_wait_for_the_wheel_is_100_ms_unless_set() {
    let pause = |value| {
        LiveConfig::default()
            .with_wheel_pause(value)
            .map(|config| config.wheel_pause_ms)
    };
    assert_eq!(LiveConfig::default().wheel_pause_ms, 100);
    for (value, ms) in [
        (None, 100),
        (Some(""), 100),
        (Some(" "), 100),
        (Some("0"), 0),
        (Some("1"), 1),
        (Some(" 250 "), 250),
        (Some("500"), 500),
    ] {
        assert_eq!(pause(value), Ok(ms), "{value:?}");
    }
    for bad in [
        "501", "65535", "65536", "-1", "+5", "1.5", "100ms", "0x64", "off",
    ] {
        assert_eq!(pause(Some(bad)), Err("invalid_wheel_pause"), "{bad}");
    }
}

/// It is sent only where the client can hold the vehicle and take the field.
#[test]
fn the_vehicle_follow_interval_applies_to_vehicles_that_are_sent() {
    let with_crews = |config: LiveConfig, crews| {
        let config = config
            .with_vehicles(Some("turret,ground"), None, None)
            .unwrap();
        let config = config.with_bot_crews(crews).unwrap();
        config.follow_interval()
    };
    let ground = |config| with_crews(config, Some("apcs"));
    let base = LiveConfig::default;
    assert_eq!(ground(base()), Some(150));
    assert_eq!(base().follow_interval(), None, "no ground vehicles");
    for crews in [None, Some("")] {
        assert_eq!(with_crews(base(), crews), None, "no bot drives");
    }
    assert_eq!(with_crews(base(), Some("escorts")), Some(150));
    let off = base().with_vehicle_follow(Some("0")).unwrap();
    assert_eq!(ground(off), None);
    let aid = |fills| {
        let config = base()
            .with_vehicles(Some("turret,ground"), None, None)
            .unwrap();
        let config = config.with_ground_create_fields(Some(fills)).unwrap();
        config
            .with_bot_crews(Some("apcs"))
            .unwrap()
            .follow_interval()
    };
    assert_eq!(aid("f2=0"), None);
    assert_eq!(aid("f13=0"), Some(150));
    // The bisecting aids take the type, the field or every update away.
    let types = base().with_diagnostics(Some("character"), None).unwrap();
    assert_eq!(ground(types), None);
    let fields = base().with_bisect(Some("ground:0,1"), None).unwrap();
    assert_eq!(ground(fields), None);
    let fields = base().with_bisect(Some("ground:2"), None).unwrap();
    assert_eq!(ground(fields), Some(150));
    let updates = base().with_bisect(None, Some("0x0008")).unwrap();
    assert_eq!(ground(updates), None);
}

#[test]
fn bot_crews_take_turrets_escorts_and_apcs_and_refuse_the_rest() {
    assert_eq!(LiveConfig::default().bot_crews, BotCrews::default());
    let sending = |families| {
        LiveConfig::default()
            .with_vehicles(Some(families), None, None)
            .unwrap()
    };
    let sent = || sending("emplacement,turret,ground");
    let crews = |[turrets, escorts, apcs]: [bool; 3]| BotCrews {
        turrets,
        escorts,
        apcs,
    };
    let (on, off) = (true, false);
    for (value, expected, named) in [
        (None, [off, off, off], vec![]),
        (Some(""), [off, off, off], vec![]),
        (Some("  "), [off, off, off], vec![]),
        (Some(" turrets "), [on, off, off], vec!["turrets"]),
        (Some("escorts"), [off, on, off], vec!["escorts"]),
        (Some("apcs"), [off, off, on], vec!["apcs"]),
        (
            Some("escorts, turrets"),
            [on, on, off],
            vec!["turrets", "escorts"],
        ),
        (
            Some("apcs,escorts,turrets"),
            [on, on, on],
            vec!["turrets", "escorts", "apcs"],
        ),
    ] {
        let parsed = sent().with_bot_crews(value).map(|config| config.bot_crews);
        assert_eq!(parsed, Ok(crews(expected)), "{value:?}");
        assert_eq!(parsed.unwrap().describe(), named, "{value:?}");
    }
    for (value, error) in [
        ("rockets", "v212_bot_crews_not_built"),
        ("turrets,rockets", "v212_bot_crews_not_built"),
        ("apcs,rockets", "v212_bot_crews_not_built"),
        ("escort", "unknown_v212_bot_crews"),
        ("apc", "unknown_v212_bot_crews"),
        ("turrets,,", "unknown_v212_bot_crews"),
        ("1", "unknown_v212_bot_crews"),
    ] {
        assert_eq!(
            sent().with_bot_crews(Some(value)).err(),
            Some(error),
            "{value}"
        );
    }
    // A client that is sent no turret could never show or take the gun, and
    // one that is sent no vehicle sees nobody drive.
    for (families, value, error) in [
        (
            "ground",
            "turrets",
            Some("v212_bot_crews_require_emplacement_and_turret"),
        ),
        (
            "emplacement,turret",
            "escorts",
            Some("v212_bot_crews_require_ground"),
        ),
        (
            "emplacement,turret",
            "turrets,apcs",
            Some("v212_bot_crews_require_ground"),
        ),
        ("emplacement,turret", "turrets", None),
        ("ground", "escorts", None),
        ("ground", "apcs", None),
    ] {
        let config = sending(families).with_bot_crews(Some(value));
        assert_eq!(config.err(), error, "{families} {value}");
    }
}
