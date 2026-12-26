//! Synthetic checks that world bots on a protocol 1793 world take the same
//! boundary path as human Characters and stay outside the test-only spawn
//! correction. Invented names, positions and indices only.
use super::identity_tests::populated_engine;
use super::*;
use crate::protocol_v212::live_objects::{self, BitIn, IndexMap};

/// The identity carried in a Character's CharacterInfo field.
#[derive(Debug, PartialEq)]
struct Identity {
    team: u64,
    faction: u64,
    class: u64,
    name: Vec<u8>,
    client: u64,
    squad: u64,
}

/// Reads an ObjectUpdate's single Character up to its CharacterInfo field.
/// `type_bits` and `team_bits` select the v1.0 or the 2.12 frame.
fn character_identity(bytes: &[u8], type_bits: usize, team_bits: usize) -> (u16, Identity) {
    let mut bits = BitIn::new(bytes);
    assert_eq!(bits.read(16).unwrap(), 0x0008);
    bits.read(32).unwrap();
    bits.read(32).unwrap();
    bits.read(16).unwrap();
    let mask = bits.read(type_bits).unwrap();
    assert_eq!(mask, 1 << 3, "a bot snapshot carries one Character list");
    bits.read(32).unwrap();
    assert_eq!(bits.read(1).unwrap(), 1);
    let index = bits.read(16).unwrap() as u16;
    // Field 0 (1 bit), field 1 (u16), field 2 (never written by the engine).
    if bits.read(1).unwrap() == 1 {
        bits.read(1).unwrap();
    }
    if bits.read(1).unwrap() == 1 {
        bits.read(16).unwrap();
    }
    assert_eq!(
        bits.read(1).unwrap(),
        0,
        "field 2 has no transcodable width"
    );
    assert_eq!(bits.read(1).unwrap(), 1, "the snapshot names the bot");
    let team = bits.read(team_bits).unwrap();
    let faction = bits.read(8).unwrap();
    let class = bits.read(8).unwrap();
    let length = bits.read(16).unwrap() as usize;
    let name = (0..length).map(|_| bits.read(8).unwrap() as u8).collect();
    let client = bits.read(16).unwrap();
    let squad = bits.read(16).unwrap();
    (
        index,
        Identity {
            team,
            faction,
            class,
            name,
            client,
            squad,
        },
    )
}

#[test]
fn bot_character_snapshots_round_trip_through_the_212_transcoder() {
    let engine = populated_engine("Synthetic Transcode");
    assert_eq!(engine.bot_registry.bots.len(), 2);
    let mut teams = BTreeSet::new();
    for bot in engine.bot_registry.bots.values() {
        let v1 = bot
            .snapshot(Duration::ZERO, engine.wire_profile, false)
            .unwrap();
        for entries in [1, 2] {
            let up = live_objects::to_v212(&v1, entries, u32::MAX, &IndexMap::default());
            assert!(up.notes.is_empty(), "{:?}", up.notes);
            let (index, v212) = character_identity(&up.bytes, live_objects::V212_TYPE_BITS, 2);
            let (v1_index, v1_identity) = character_identity(&v1, live_objects::V1_TYPE_BITS, 1);
            assert_eq!(index, bot.target.object_index);
            assert_eq!(index, v1_index);
            // The 2-bit team, name, client and squad carry the engine's values.
            assert_eq!(v212, v1_identity);
            assert_eq!(
                v212.name,
                bot.target.display_name.as_deref().unwrap().as_bytes()
            );
            assert_eq!(v212.faction, u64::from(bot.target.faction));
            teams.insert(v212.team);
            let back = live_objects::to_v1(&up.bytes, entries, &IndexMap::default()).unwrap();
            assert!(back.notes.is_empty(), "{:?}", back.notes);
            assert_eq!(back.bytes, v1);
            replication::ObjectUpdate::decode_with_profile(&back.bytes, engine.wire_profile)
                .unwrap();
        }
    }
    assert_eq!(teams, BTreeSet::from([0, 1]), "one bot per team");
}

#[test]
fn spawn_corrections_never_move_world_bots() {
    use crate::development_spawn_correction::Config;
    let mut config = Config::default();
    for faction in 0..3 {
        config = config
            .with_point(
                faction,
                replication::CharacterPosition {
                    x: 9.,
                    y: 0.,
                    z: 9.,
                },
            )
            .unwrap();
    }
    let mut engine =
        populated_engine("Synthetic Correction").with_development_spawn_correction(config);
    engine.enable_world_ticks();
    let before: Vec<_> = engine
        .bot_registry
        .bots
        .values()
        .map(|b| (b.target.object_index, b.target.runtime.unwrap().position))
        .collect();
    assert_eq!(before.len(), 2);
    // Well past the default delay and the acknowledgement timeout.
    for ms in (0..=12_000).step_by(50) {
        let response =
            engine.tick_world(Duration::from_millis(ms), ms / 1000, format!("tick-{ms}"));
        assert!(response.ok, "{:?}", response.error);
    }
    let log = std::str::from_utf8(&engine.writer).unwrap();
    assert!(
        !log.contains("\"development_spawn_correction\""),
        "a world bot was corrected"
    );
    // The synthetic slots stand well away from the correction point.
    for (index, start) in before {
        assert!((start.x - 9.).hypot(start.z - 9.) > 5.);
        let bot = engine
            .bot_registry
            .bots
            .values()
            .find(|b| b.target.object_index == index)
            .unwrap();
        let now = bot.target.runtime.unwrap().position;
        assert!(
            (now.x - 9.).hypot(now.z - 9.) > 5.,
            "bot {index} was moved to the correction point"
        );
    }
}
