//! SYNTHETIC checks of the 2.12 command abilities: eight commands in the 2.12
//! numbering, one effect row per faction. Invented map, tuning and lists.
use super::*;
use crate::{
    active_abilities::{Ability, CommandProperty, CommandRole, CommandTable, Side},
    active_ability_effects::{
        BlastFalloff, ClusterRules, EffectRules, GasBombardmentRules, GuidedArtilleryRules,
        PrecisionStrikeRules, StrafingRunRules,
    },
    active_ability_engine::Setup,
    active_ability_engine_tests as fixture,
    active_ability_sensor::{ReconUavRules, SensorRules},
    active_ability_state::{
        NativeAbilityData, NativeAbilityScope, NativeAbilityUpdate, NativeCooldowns,
        native_ability_mask, v212_mask,
    },
    protocol_v212::live_objects::{BitIn, IndexKind, IndexMap, split_v1, to_v212},
};

const V212_TYPE_BITS: usize = 23;

fn effect(ability: Ability) -> EffectRules {
    let shells = |damage| ClusterRules {
        delay_ms: 12,
        damage_delay_ms: 15,
        interval_ms: 8,
        count: 3,
        scatter_radius: 0.25,
        damage,
        inner_radius: 2.,
        inner_scale: 0.5,
        outer_radius: 5.,
        outer_scale: 0.,
    };
    let falloff = BlastFalloff {
        outer_radius: 5.,
        outer_scale: 0.,
        inner_radius: 2.,
        inner_scale: 0.5,
    };
    match ability {
        Ability::ClusterBomb => EffectRules::Cluster(shells(17.)),
        Ability::MortarBarrage => EffectRules::MortarBarrage(shells(19.)),
        Ability::PrecisionStrike => {
            EffectRules::PrecisionStrike(PrecisionStrikeRules { delay_ms: 12 })
        }
        Ability::GuidedArtillery => EffectRules::GuidedArtillery(GuidedArtilleryRules {
            delay_ms: 12,
            damage_delay_ms: 5,
            effective_radius: 30.,
        }),
        Ability::Sensor => EffectRules::Sensor(SensorRules {
            delay_ms: 12,
            duration_ms: 41,
            attacker_radius: 29.,
            defender_radius: 19.,
            speed_threshold: 0.,
            detection_seconds: Some(3.),
        }),
        Ability::ReconUav => EffectRules::ReconUav(ReconUavRules {
            delay_ms: 12,
            duration_ms: 41,
            radius: 29.,
            speed_threshold: 0.,
            detection_seconds: 2.,
        }),
        Ability::GasBombardment => EffectRules::GasBombardment(GasBombardmentRules {
            delay_ms: 12,
            damage_delay_ms: 5,
            duration_ms: 40,
            interval_ms: 5,
            num_bomblets: 2,
            bomblet_damage: 9.,
            bomblet: falloff,
            gas_damage_per_second: 3.,
            gas: falloff,
        }),
        Ability::StrafingRun => EffectRules::StrafingRun(StrafingRunRules {
            delay_ms: 12,
            damage_delay_ms: 5,
            duration_ms: 40,
            interval_ms: 5,
            strafe_length: 30.,
            deviation_radius: 1.,
            bomblet_damage: 9.,
            bomblet: falloff,
        }),
        Ability::None => unreachable!(),
    }
}

pub(crate) fn setup() -> Setup {
    let mut setup = fixture::setup();
    let table = CommandTable::V212.abilities();
    setup.rules.schema_version = 2;
    setup.rules.commands = table
        .iter()
        .map(|&ability| CommandProperty {
            ability,
            source_member: format!("invented-{ability:?}"),
            source_sha256: "ab".repeat(32),
            cooldown_ms: 100,
            delay_ms: 12,
        })
        .collect();
    for mode in &mut setup.rules.modes {
        (mode.squad, mode.platoon) = match (mode.players, mode.side) {
            (64, _) => Default::default(),
            (_, Side::Attacker) => (
                vec![Ability::ClusterBomb, Ability::ReconUav],
                vec![Ability::PrecisionStrike, Ability::StrafingRun],
            ),
            (_, Side::Defender) => (
                vec![Ability::MortarBarrage, Ability::GuidedArtillery],
                vec![Ability::Sensor, Ability::GasBombardment],
            ),
        };
    }
    setup.effects = [Side::Attacker, Side::Defender]
        .into_iter()
        .flat_map(|side| {
            (0..3).flat_map(move |faction| {
                table
                    .iter()
                    .map(move |&ability| (side, faction, ability, effect(ability)))
            })
        })
        .collect();
    setup
}

/// The ordinary arena with the 2.12 abilities and one squad leader.
pub(crate) fn configured(mutate: impl FnOnce(&mut Setup)) -> Engine<Vec<u8>> {
    let mut engine = fixture::configured();
    let mut setup = setup();
    mutate(&mut setup);
    engine.active_abilities = Some(std::sync::Arc::new(setup).runtime().unwrap());
    fixture::add_ready(&mut engine, 0);
    engine.match_started = true;
    engine.reconcile_squad_leaders().unwrap();
    engine
}

pub(crate) fn last_command(engine: &Engine<Vec<u8>>) -> Value {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["decoded"]["type"] == "command_ability")
        .unwrap()
}

fn denial(engine: &mut Engine<Vec<u8>>, ability: Ability, now: u64) -> Value {
    let done = fixture::activate(engine, fixture::request(16, ability), 0, now);
    assert!(done.ok, "{:?}", done.error);
    last_command(engine)["gameplay_denial"].clone()
}

#[test]
fn the_212_table_is_complete_or_refused() {
    assert_eq!(setup().validate(), Ok(()));
    assert!(setup().has_platoon_effects());
    let mut missing = setup();
    missing.effects.pop();
    assert_eq!(missing.validate(), Err("incomplete_active_ability_effects"));
    // Eight commands are not a v1.0 table, and six not a 2.12 one.
    let mut old = setup();
    old.rules.schema_version = 1;
    assert_eq!(old.validate(), Err("invalid_retail_ability_rules"));
    let mut short = setup();
    short.rules.commands.pop();
    assert_eq!(short.validate(), Err("invalid_retail_ability_rules"));
    // A v1.0 table cannot name a 2.12 ability.
    let mut mixed = fixture::setup();
    mixed.rules.commands[0].ability = Ability::MortarBarrage;
    assert_eq!(mixed.validate(), Err("invalid_retail_command_properties"));
}

#[test]
fn masks_follow_the_212_numbers_and_keep_the_filler_bits() {
    for (slot, ability) in CommandTable::V212.abilities().iter().enumerate() {
        assert_eq!(v212_mask(native_ability_mask(*ability).unwrap()), 1 << slot);
        assert_eq!(Ability::from_code(ability.code()), Ok(*ability));
    }
    assert_eq!(v212_mask(0), 0);
    assert_eq!(v212_mask(u16::MAX), u16::MAX);
    assert_eq!(
        v212_mask(!native_ability_mask(Ability::MortarBarrage).unwrap()),
        !2
    );
}

#[test]
fn each_leader_gets_the_commands_of_its_side() {
    let engine = configured(|_| {});
    let runtime = engine.active_abilities.as_ref().unwrap();
    for (side, role, expected) in [
        (Side::Attacker, CommandRole::SquadLeader, 0b0001_0001),
        (Side::Attacker, CommandRole::PlatoonLeader, 0b0100_0100),
        (Side::Defender, CommandRole::SquadLeader, 0b1000_0010),
        (Side::Defender, CommandRole::PlatoonLeader, 0b0010_1000),
    ] {
        assert_eq!(v212_mask(runtime.available(1, side, role)), expected);
        assert_eq!(v212_mask(runtime.available(2, side, role)), expected);
        assert_eq!(runtime.available(0, side, role), 0);
        // Interdiction's own lists are not in these rules.
        assert_eq!(runtime.available(3, side, role), 0);
    }
}

#[test]
fn a_defending_squad_leader_fires_a_mortar_barrage() {
    let mut engine = configured(|_| {});
    assert_eq!(
        denial(&mut engine, Ability::ClusterBomb, 20),
        "command_unavailable_in_mode"
    );
    assert_eq!(
        denial(&mut engine, Ability::Sensor, 20),
        "command_unavailable_in_mode"
    );
    assert_eq!(denial(&mut engine, Ability::MortarBarrage, 20), Value::Null);
    let event = last_command(&engine);
    assert_eq!(event["decoded"]["accepted"], true);
    assert_eq!(event["decoded"]["ability"], "MortarBarrage");
    assert!(engine.command_effect_active_for_test(Ability::MortarBarrage));
    // The platoon clock, then its own.
    assert_eq!(
        denial(&mut engine, Ability::GuidedArtillery, 29),
        "command_cooldown"
    );
    assert_eq!(
        denial(&mut engine, Ability::MortarBarrage, 119),
        "command_cooldown"
    );
    assert_eq!(
        denial(&mut engine, Ability::MortarBarrage, 120),
        Value::Null
    );
}

#[test]
fn a_target_past_the_teams_own_border_is_refused() {
    let mut engine = configured(|_| {});
    let square = map_border::tests::square;
    // The defenders' outline leaves (20, 23) out; the attackers' has it.
    let border = |teams: [Vec<[f64; 2]>; 2]| {
        let document = map_border::tests::document("synthetic_ability_arena", &teams);
        Some(std::sync::Arc::new(
            map_border::Borders::from_json(&document.to_string()).unwrap(),
        ))
    };
    engine.map_border = border([square(0., 200.), square(50., 200.)]);
    assert_eq!(
        denial(&mut engine, Ability::MortarBarrage, 20),
        "command_target_outside_level"
    );
    engine.map_border = border([square(50., 200.), square(0., 200.)]);
    assert_eq!(denial(&mut engine, Ability::MortarBarrage, 20), Value::Null);
}

#[test]
fn a_disabled_ability_is_refused_until_the_script_enables_it() {
    let mut engine = configured(|_| {});
    let mask = native_ability_mask(Ability::MortarBarrage).unwrap();
    engine
        .set_acquisition_command_enabled(4, mask, false)
        .unwrap();
    assert_eq!(
        denial(&mut engine, Ability::MortarBarrage, 20),
        "command_disabled_by_platoon"
    );
    engine
        .set_acquisition_command_enabled(4, mask, true)
        .unwrap();
    assert_eq!(denial(&mut engine, Ability::MortarBarrage, 20), Value::Null);
    // v1.0 rules do not know the bit.
    let mut v1 = fixture::configured();
    assert_eq!(
        v1.set_acquisition_command_enabled(4, mask, true),
        Err("invalid_acquisition_command_mask")
    );
}

/// Skips the frame header; returns the reader at the first list and the mask.
pub(crate) fn list(bytes: &[u8]) -> (BitIn<'_>, u64) {
    let mut bits = BitIn::new(bytes);
    assert_eq!(bits.read(16).unwrap(), 8);
    bits.read(32 + 32).unwrap();
    bits.read(16).unwrap();
    let mask = bits.read(V212_TYPE_BITS).unwrap();
    bits.read(32).unwrap();
    (bits, mask)
}
pub(crate) fn optional(bits: &mut BitIn<'_>, width: usize) -> Option<u64> {
    (bits.read(1).unwrap() == 1).then(|| bits.read(width).unwrap())
}
pub(crate) fn ability_data(bits: &mut BitIn<'_>) -> Option<(f32, u64, u64)> {
    (bits.read(1).unwrap() == 1).then(|| {
        let x = f32::from_bits(bits.read(32).unwrap() as u32);
        bits.read(64).unwrap();
        let squad = bits.read(16).unwrap();
        bits.read(33).unwrap();
        (x, squad, bits.read(32).unwrap())
    })
}

#[test]
fn squad_ability_state_reaches_a_212_client_in_its_own_slots() {
    let mut engine = configured(|_| {});
    assert_eq!(denial(&mut engine, Ability::MortarBarrage, 20), Value::Null);
    engine
        .queue_active_ability_state(Duration::from_millis(21), 1)
        .unwrap();
    let map = IndexMap::default().with(IndexKind::Squad, "16=40").unwrap();
    let sent: Vec<_> = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .flat_map(|actor| &actor.pending_shared)
        .map(|packet| to_v212(packet, 1, u32::MAX, &map))
        .collect();
    assert!(sent.iter().all(|done| done.notes.is_empty()), "{sent:?}");

    let (mut bits, _) = sent
        .iter()
        .map(|done| list(&done.bytes))
        .find(|(_, mask)| *mask == 1 << 9)
        .expect("a Squad update");
    assert_eq!(bits.read(1).unwrap(), 1);
    assert_eq!(bits.read(16).unwrap(), 40);
    assert_eq!(bits.read(18).unwrap(), 0); // the roster update's fields
    assert_eq!(bits.read(1).unwrap(), 0); // 1: Cluster Bomb
    assert_eq!(
        ability_data(&mut bits),
        Some((20., 40, u64::from(u32::MAX)))
    );
    assert_eq!(bits.read(6).unwrap(), 0);
    assert_eq!(optional(&mut bits, 16), Some(0b0000_0010)); // running
    assert_eq!(optional(&mut bits, 16), Some(0b1000_0010)); // available
    assert_eq!(optional(&mut bits, 8), Some(0));
    assert_eq!(optional(&mut bits, 16), None); // spawn members
    assert_eq!(bits.read(1).unwrap(), 0);

    // Eight platoons, in updates of six at most.
    let mut platoons = Vec::new();
    for (mut bits, _) in sent
        .iter()
        .map(|done| list(&done.bytes))
        .filter(|(_, mask)| *mask == 1 << 11)
    {
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap();
            assert_eq!(optional(&mut bits, 1), Some(1));
            assert_eq!(optional(&mut bits, 16), Some(0x105));
            assert_eq!(bits.read(8).unwrap(), 0);
            assert!(optional(&mut bits, 16).is_some()); // leader
            assert_eq!(optional(&mut bits, 16), Some(0xffff)); // enabled
            assert_eq!(optional(&mut bits, 16), Some(0));
            let expected = if index < 4 { 0b0100_0100 } else { 0b0010_1000 };
            assert_eq!(optional(&mut bits, 16), Some(expected));
            assert_eq!(optional(&mut bits, 8), Some(0));
            platoons.push(index);
        }
    }
    assert_eq!(platoons, (0..8).collect::<Vec<_>>());
}

#[test]
fn a_full_batch_fits_one_212_message_and_splits() {
    let profile = fixture::configured().wire_profile;
    let batch = |scope: fn(u16) -> NativeAbilityScope| {
        let updates: Vec<_> = (0..6)
            .map(|index| {
                let mut update =
                    NativeAbilityUpdate::new(scope(index)).for_table(CommandTable::V212);
                update.data = [Some(NativeAbilityData::default()); 8];
                update.active_mask = Some(0xff);
                update.available_mask = Some(0xff);
                update.shadow_modifier_percent = Some(0);
                update
            })
            .collect();
        NativeAbilityUpdate::encode_batch(&updates, 2, 21, profile).unwrap()
    };
    for (packet, wire_type) in [
        (batch(NativeAbilityScope::Squad), 9),
        (batch(NativeAbilityScope::Platoon), 11),
    ] {
        let done = to_v212(&packet, 1, u32::MAX, &IndexMap::default());
        assert!(done.notes.is_empty(), "{:?}", done.notes);
        assert!(done.bytes.len() <= 1_397);
        assert_eq!(list(&done.bytes).1, 1 << wire_type);
        let halves = split_v1(&packet, 1, &IndexMap::default()).unwrap();
        for half in halves {
            let done = to_v212(&half, 1, u32::MAX, &IndexMap::default());
            assert!(done.notes.is_empty());
            assert_eq!(list(&done.bytes).1, 1 << wire_type);
        }
    }
    // A 2.12 ability has no place in a v1.0 update.
    let mut v1 = NativeAbilityUpdate::new(NativeAbilityScope::Squad(0));
    v1.data[6] = Some(NativeAbilityData::default());
    assert_eq!(
        v1.encode(2, 21, profile),
        Err("native_ability_without_v1_slot")
    );
}

#[test]
fn company_state_keeps_its_fields_under_the_new_number() {
    let profile = fixture::configured().wire_profile;
    let mut update = strategic_replication::CompanyUpdate::new(1);
    update.active = Some(true);
    update.owner_index = Some(0x105);
    update.leader_index = Some(9);
    update.active_mask = Some(4);
    update.available_mask = Some(0xa5);
    let packet =
        strategic_replication::CompanyUpdate::encode_batch(&[update], 2, 21, profile).unwrap();
    let done = to_v212(&packet, 1, u32::MAX, &IndexMap::default());
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut bits, mask) = list(&done.bytes);
    assert_eq!(mask, 1 << 12);
    assert_eq!(bits.read(1).unwrap(), 1);
    assert_eq!(bits.read(16).unwrap(), 1);
    assert_eq!(optional(&mut bits, 1), Some(1));
    assert_eq!(optional(&mut bits, 16), Some(0x105));
    assert_eq!(bits.read(9).unwrap(), 0);
    for expected in [9, 4, 0xa5] {
        assert_eq!(optional(&mut bits, 16), Some(expected));
    }
}

#[test]
fn cooldowns_hold_the_two_new_commands_separately() {
    let rules = setup().rules;
    let mut clocks = NativeCooldowns::new(&rules).unwrap();
    let scope = NativeAbilityScope::Squad(16);
    clocks
        .record(
            scope,
            Ability::MortarBarrage,
            20,
            active_ability_state::NativeActivationOutcome::Activated,
        )
        .unwrap();
    assert_eq!(
        clocks.remaining_ms(scope, Ability::MortarBarrage, 30, 0.),
        Ok(90)
    );
    assert_eq!(clocks.remaining_ms(scope, Ability::ReconUav, 30, 0.), Ok(0));
    clocks.refresh_team(1).unwrap();
    assert_eq!(
        clocks.remaining_ms(scope, Ability::MortarBarrage, 30, 0.),
        Ok(0)
    );
}
