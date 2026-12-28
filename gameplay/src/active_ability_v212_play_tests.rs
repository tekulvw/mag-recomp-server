//! SYNTHETIC play with the 2.12 abilities: who may order, who is marked, what
//! an officer's order does from the 2.12 bytes on, and what latecomers see.
use super::*;
use crate::{
    active_abilities::{Ability, StrategicRequest},
    active_ability_engine::{AntiAir, Setup},
    active_ability_engine_tests::{activate, actor_mut, add_ready, prepare_effect_tick, request},
    active_ability_precision::PrecisionTarget,
    active_ability_v212_tests::{ability_data, configured, last_command, list, optional, setup},
    protocol_v212::{
        OptIn,
        live::{Dialect, Inbound, LiveConfig},
        live_objects::{IndexMap, to_v212},
    },
    strategic_abilities::StrategicAbility,
    strategic_engine_tests::{fixture, reserve_actor},
};
use std::{collections::BTreeMap, sync::Arc};

type Native = BTreeMap<u32, acquisition_character_effects::NativeState>;

/// Every role on both teams (0 and 3 lead the companies, 1 and 4 a platoon,
/// 2 and 5 a squad) with the 2.12 commands and the officers' orders.
fn officers(mutate: impl FnOnce(&mut Setup)) -> Engine<Vec<u8>> {
    let mut engine = fixture();
    let old = engine.active_abilities.take().unwrap().setup;
    let mut setup = setup();
    setup.rules.strategic = old.rules.strategic.clone();
    for mode in &mut setup.rules.modes {
        let same = |other: &&active_abilities::Mode| {
            other.players == mode.players && other.side == mode.side
        };
        mode.strategic = old.rules.modes.iter().find(same).unwrap().strategic.clone();
    }
    mutate(&mut setup);
    engine.active_abilities = Some(Arc::new(setup).runtime().unwrap());
    engine
}

fn tick(engine: &mut Engine<Vec<u8>>, native: &mut Native, millis: u64) {
    let staged = prepare_effect_tick(engine, native, millis).unwrap();
    engine
        .record_acquisition_character_effects(staged, native, 1)
        .unwrap();
    engine
        .queue_active_ability_state(Duration::from_millis(millis), 1)
        .unwrap();
}

fn stand(engine: &mut Engine<Vec<u8>>, player: u16, millis: u64) {
    let position = replication::CharacterPosition {
        x: 100.,
        y: 3.,
        z: 100.,
    };
    actor_mut(engine, player).tracking.server_position(
        position,
        player_tracking::PositionOrigin::ServerSpawn,
        millis,
    );
}

/// The marks a recipient was sent since the last call, oldest first.
fn marks(engine: &mut Engine<Vec<u8>>, recipient: u16) -> Vec<(u32, bool)> {
    let profile = engine.wire_profile;
    let mut found = Vec::new();
    for wire in std::mem::take(&mut actor_mut(engine, recipient).pending_shared) {
        let update = replication::ObjectUpdate::decode_with_profile(&wire, profile).unwrap();
        if update.header.object_type_mask != 1 << 3 {
            continue;
        }
        let mut bits = replication::BitReader::with_profile(&wire, profile);
        bits.position = profile.header_bits();
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap();
            assert_eq!(bits.read(10).unwrap(), 0);
            assert_eq!(bits.read(1).unwrap(), 1);
            found.push((index, bits.read(1).unwrap() == 1));
            assert_eq!(bits.read(10).unwrap(), 0);
            assert_eq!(bits.read(1).unwrap(), 1); // the jammer bit
            bits.read(1).unwrap();
        }
    }
    found
}

/// A Recon UAV over one enemy human, who never moves.
fn uav() -> Engine<Vec<u8>> {
    let mut engine = configured(|setup| {
        for mode in &mut setup.rules.modes {
            if mode.players != 64 && !mode.squad.contains(&Ability::ReconUav) {
                mode.squad.push(Ability::ReconUav);
            }
        }
        for row in &mut setup.effects {
            if let active_ability_effects::EffectRules::ReconUav(rules) = &mut row.3 {
                rules.radius = 200.;
                rules.duration_ms = 4_000;
                rules.detection_seconds = 0.5;
            }
        }
    });
    add_ready(&mut engine, 1);
    let target = actor_mut(&mut engine, 1);
    target.squad_catalog = Arc::new(target.squad_catalog.for_squad(0).unwrap());
    target.reservation.character.faction = 0;
    engine.reconcile_squad_leaders().unwrap();
    stand(&mut engine, 1, 10);
    assert!(activate(&mut engine, request(16, Ability::ReconUav), 0, 20).ok);
    assert_eq!(last_command(&engine)["decoded"]["accepted"], true);
    engine
}

#[test]
fn a_recon_uav_marks_a_standing_enemy_and_forgets_the_mark_once_told() {
    let mut engine = uav();
    let mut native = Native::default();
    // Threshold 0 is met by no speed at all: "at least", not "faster than".
    for (at, sampled) in [(40, 35), (60, 55), (80, 75)] {
        stand(&mut engine, 1, sampled);
        tick(&mut engine, &mut native, at);
    }
    assert_eq!(marks(&mut engine, 0), [(1, true)]);
    let runtime = engine.active_abilities.as_ref().unwrap();
    assert_eq!(runtime.marked_for_test(), [1]);

    // Marked to the end of the flight, he keeps standing there after it.
    stand(&mut engine, 1, 3_995);
    tick(&mut engine, &mut native, 4_000);
    tick(&mut engine, &mut native, 4_100);
    assert!(marks(&mut engine, 0).is_empty(), "still the same mark");
    tick(&mut engine, &mut native, 4_700);
    assert_eq!(marks(&mut engine, 0), [(1, false)]);
    let runtime = engine.active_abilities.as_ref().unwrap();
    assert!(runtime.marked_for_test().is_empty());
    let version = runtime.version_for_test();
    tick(&mut engine, &mut native, 4_800);
    assert!(marks(&mut engine, 0).is_empty());
    let runtime = engine.active_abilities.as_ref().unwrap();
    assert_eq!(runtime.version_for_test(), version);
}

#[test]
fn the_dead_are_not_marked_and_lose_the_mark_they_had() {
    let mut engine = uav();
    let mut native = Native::default();
    for (at, sampled) in [(40, 35), (60, 55)] {
        stand(&mut engine, 1, sampled);
        tick(&mut engine, &mut native, at);
    }
    assert_eq!(marks(&mut engine, 0), [(1, true)]);
    // His last position stays in the book, and he may not come back for long.
    actor_mut(&mut engine, 1).life = CharacterLife::AwaitingRespawn { generation: 1 };
    tick(&mut engine, &mut native, 80);
    assert_eq!(marks(&mut engine, 0), [(1, false)]);
    for at in [100, 120, 140] {
        tick(&mut engine, &mut native, at);
        assert!(marks(&mut engine, 0).is_empty());
    }
    // His next life is a new one.
    actor_mut(&mut engine, 1).life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    for (at, sampled) in [(160, 155), (180, 175), (200, 195)] {
        stand(&mut engine, 1, sampled);
        tick(&mut engine, &mut native, at);
    }
    assert_eq!(marks(&mut engine, 0), [(1, true)]);
}

/// Marks reach everyone in the world, whether on the field or not.
#[test]
fn a_late_joiner_gets_a_running_mark_and_the_deploy_screen_its_end() {
    let mut engine = uav();
    let mut native = Native::default();
    add_ready(&mut engine, 2);
    actor_mut(&mut engine, 2).life = CharacterLife::AwaitingRespawn { generation: 1 };
    for (at, sampled) in [(40, 35), (60, 55), (80, 75)] {
        stand(&mut engine, 1, sampled);
        tick(&mut engine, &mut native, at);
    }
    assert_eq!(marks(&mut engine, 0), [(1, true)]);
    assert_eq!(marks(&mut engine, 2), [(1, true)], "on the deploy screen");

    // Someone joins while the mark runs, and has not spawned yet.
    add_ready(&mut engine, 3);
    actor_mut(&mut engine, 3).life = CharacterLife::AwaitingFirstSpawn;
    marks(&mut engine, 3);
    tick(&mut engine, &mut native, 100);
    assert_eq!(marks(&mut engine, 3), [(1, true)]);
    for told in [0, 2] {
        assert!(marks(&mut engine, told).is_empty(), "{told} knew it");
    }

    stand(&mut engine, 1, 3_995);
    tick(&mut engine, &mut native, 4_000);
    tick(&mut engine, &mut native, 4_700);
    for recipient in [0, 2, 3] {
        assert_eq!(marks(&mut engine, recipient), [(1, false)], "{recipient}");
    }
}

fn off_field() -> [(CharacterLife, &'static str); 3] {
    [
        (
            CharacterLife::Incapacitated {
                generation: 1,
                downed: incapacitation::Downed {
                    deadline: Duration::from_secs(90),
                    accumulated_damage_hp: 0.,
                },
            },
            "character_not_on_field",
        ),
        (CharacterLife::AwaitingFirstSpawn, "character_not_on_field"),
        (
            CharacterLife::AwaitingRespawn { generation: 1 },
            "character_dead",
        ),
    ]
}

#[test]
fn only_a_leader_on_his_feet_gives_orders() {
    for (life, reason) in off_field() {
        let mut engine = officers(|_| {});
        let standing = actor_mut(&mut engine, 2).life;
        actor_mut(&mut engine, 2).life = life;
        assert!(activate(&mut engine, request(16, Ability::MortarBarrage), 2, 20).ok);
        assert_eq!(
            last_command(&engine)["gameplay_denial"],
            format!("command_{reason}")
        );
        actor_mut(&mut engine, 0).life = life;
        let refused = order(&mut engine, 0, StrategicAbility::SensorSweep.code(), 20);
        assert_eq!(refused["decoded"]["accepted"], false);
        assert_eq!(refused["gameplay_denial"], format!("strategic_{reason}"));

        // Nothing was spent on the refusal.
        for player in [0, 2] {
            actor_mut(&mut engine, player).life = standing;
        }
        assert!(activate(&mut engine, request(16, Ability::MortarBarrage), 2, 21).ok);
        assert_eq!(last_command(&engine)["gameplay_denial"], Value::Null);
        let given = order(&mut engine, 0, StrategicAbility::SensorSweep.code(), 21);
        assert_eq!(given["decoded"]["accepted"], true, "{given}");
    }
}

/// The interception site near the objective decides, not the one near the point
/// the request claims.
#[test]
fn a_precision_strike_is_intercepted_where_its_objective_stands() {
    const TARGET: u16 = 2;
    let mut engine = officers(|setup| {
        setup.aaa = vec![
            AntiAir {
                object_index: 0,
                position: [100., 3., 100.],
            },
            AntiAir {
                object_index: 1,
                position: [20., 3., 23.],
            },
        ];
        setup.precision_targets = vec![PrecisionTarget {
            object_index: TARGET,
            team: 1,
            position: Some([101., 3., 100.]),
        }];
    });
    let hash = "bb".repeat(32);
    let catalog = objective_catalog::ObjectiveCatalog::from_json(
        &json!({
            "format":"mag_retail_objective_catalog","schema_version":1,"application_id":20231,
            "protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,"game_type":2,
            "map_name":engine.map_name(),"entity_family":12,"network_type":12,
            "source":{"authored_catalog_sha256":hash,"binding_capture_sha256":hash,
                "startup_proof_sha256":hash,"source_image_sha256":hash,
                "capture_qualification":"native_source_gameplay"},
            "objects":(0..3).map(|index| json!({"token":format!("0x0000000{}", index + 1),
                "object_index":index,"initial_state":1})).collect::<Vec<_>>(),
            "squads":(0..32).map(|index| json!({"squad_index":index,"team":index/16,
                "initial_objective_index":0,
                "authored_objectives":[{"object_index":0,"order":1}]})).collect::<Vec<_>>()
        })
        .to_string(),
    )
    .unwrap();
    let mut world = objective_control::ObjectiveWorld::new(&catalog);
    // The site by the claimed point is down, the one by the objective is not.
    let mut delta = world.snapshot(2, 10).objectives[1];
    delta.state_actor.state = replication::ObjectiveState::Completed;
    world.install_acquisition_delta(delta).unwrap();
    engine.objective_world = Some(world);

    let mut strike = request(0, Ability::PrecisionStrike);
    strike.target_id = 0x0c80_0000 | u32::from(TARGET);
    assert_eq!(strike.position, [20., 3., 23.]);
    assert!(activate(&mut engine, strike, 4, 20).ok);
    let event = last_command(&engine);
    assert_eq!(event["decoded"]["accepted"], true, "{event}");
    assert_eq!(event["decoded"]["anti_air"], 0);
    assert_eq!(event["decoded"]["enabled_at_start"], false);
}

/// One order as a 2.12 client sends it: its own message number, then the code.
fn order(engine: &mut Engine<Vec<u8>>, player: u16, code: u16, millis: u64) -> Value {
    let dialect = Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
    let [high, low] = code.to_be_bytes();
    let Inbound::Forward(bytes) = dialect.inbound(&[0x02, 0x61, high, low]).unwrap() else {
        panic!("the officer order was not forwarded");
    };
    assert_eq!(StrategicRequest::parse(&bytes).unwrap().ability_code, code);
    let done = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: format!("synthetic-order-{player}-{code}-{millis}"),
            reservation_id: format!("synthetic-reservation-{player:04}"),
            world_id: 1,
            player_id: player,
            transport: Transport::Tcp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(&bytes),
        },
        Duration::from_millis(millis),
        1,
    );
    assert!(done.ok, "{:?}", done.error);
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["decoded"]["type"] == "strategic_ability")
        .unwrap()
}

/// 2.12 numbers nine officer orders. Unlike the commands they kept their
/// numbers, so the codes cross untranslated; four have no effect here.
#[test]
fn the_212_officer_numbers_name_the_same_orders() {
    use StrategicAbility::*;
    let named: BTreeMap<u16, StrategicAbility> = [
        (1, SensorSweep),
        (3, Blockade),
        (6, SignalsJamming),
        (7, RapidRedeploy),
        (8, TacticalStrike),
    ]
    .into();
    for (player, side_order) in [(3, Blockade), (0, RapidRedeploy)] {
        for code in 0..=10 {
            let mut engine = officers(|_| {});
            let event = order(&mut engine, player, code, 20);
            let expected = named.get(&code).is_some_and(|ability| {
                *ability == side_order || !matches!(ability, Blockade | RapidRedeploy)
            });
            assert_eq!(event["decoded"]["accepted"], expected, "{code}: {event}");
            assert_eq!(event["gameplay_denial"].is_null(), expected, "{event}");
            let running = engine
                .active_abilities
                .as_ref()
                .and_then(|runtime| runtime.company_for_test(actor(&engine, player).team()))
                .unwrap();
            assert_eq!(running, if expected { 1 << (code - 1) } else { 0 });
        }
    }
}

fn actor(engine: &Engine<Vec<u8>>, player: u16) -> &Active {
    engine
        .active
        .iter()
        .chain(engine.peers.values())
        .find(|actor| actor.reservation.player == player)
        .unwrap()
}

#[derive(Debug, Default, PartialEq)]
struct Seen {
    /// Running commands by squad, and the numbers of the commands on offer.
    squads: BTreeMap<u64, (u64, u64)>,
    platoons: BTreeMap<u64, u64>,
    /// Running orders by company, and how many orders it has given.
    companies: BTreeMap<u64, (u64, usize)>,
}

/// What a 2.12 client reads from everything a player has been queued.
fn seen(engine: &mut Engine<Vec<u8>>, player: u16) -> Seen {
    let mut seen = Seen::default();
    for packet in std::mem::take(&mut actor_mut(engine, player).pending_shared) {
        let done = to_v212(&packet, 1, u32::MAX, &IndexMap::default());
        assert!(done.notes.is_empty(), "{:?}", done.notes);
        let (mut bits, mask) = list(&done.bytes);
        if ![1 << 9, 1 << 11, 1 << 12].contains(&mask) {
            continue;
        }
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap();
            if mask == 1 << 9 {
                assert_eq!(bits.read(18).unwrap(), 0);
                for _ in 0..8 {
                    ability_data(&mut bits);
                }
                let running = optional(&mut bits, 16).unwrap();
                let offered = optional(&mut bits, 16).unwrap();
                optional(&mut bits, 8);
                optional(&mut bits, 16);
                seen.squads.insert(index, (running, offered));
                continue;
            }
            optional(&mut bits, 1);
            optional(&mut bits, 16);
            let entries = if mask == 1 << 11 { 8 } else { 9 };
            let given = (0..entries).filter_map(|_| ability_data(&mut bits)).count();
            optional(&mut bits, 16); // leader
            if mask == 1 << 11 {
                optional(&mut bits, 16); // enabled
                optional(&mut bits, 16); // running
                let offered = optional(&mut bits, 16).unwrap();
                seen.platoons.insert(index, offered);
            } else {
                let running = optional(&mut bits, 16).unwrap();
                optional(&mut bits, 16);
                seen.companies.insert(index, (running, given));
            }
            optional(&mut bits, 8);
        }
    }
    seen
}

#[test]
fn an_officers_order_runs_from_the_212_bytes_to_every_212_client() {
    let mut engine = officers(|_| {});
    let mut native = Native::default();
    tick(&mut engine, &mut native, 10);
    for player in [0, 3] {
        let before = seen(&mut engine, player);
        assert_eq!(before.companies[&0].0, 0);
        assert_eq!(before.companies[&1].0, 0);
    }
    let given = order(&mut engine, 0, 6, 20);
    assert_eq!(given["decoded"]["accepted"], true, "{given}");
    tick(&mut engine, &mut native, 21);
    for player in [0, 3] {
        let running = seen(&mut engine, player);
        assert_eq!(running.companies[&1].0, 1 << 5);
        assert!(!running.companies.contains_key(&0), "nothing new there");
    }
    // The other side's orders are jammed as long as it runs, and no longer.
    let jammed = order(&mut engine, 3, 3, 30);
    assert_eq!(jammed["decoded"]["accepted"], false);
    assert_eq!(jammed["gameplay_denial"], "strategic_commands_jammed");
    tick(&mut engine, &mut native, 61);
    assert_eq!(seen(&mut engine, 3).companies[&1].0, 0);
    let free = order(&mut engine, 3, 3, 62);
    assert_eq!(free["decoded"]["accepted"], true, "{free}");
}

#[test]
fn a_late_joiner_and_a_player_on_the_deploy_screen_get_the_running_state() {
    let mut engine = officers(|_| {});
    let mut native = Native::default();
    actor_mut(&mut engine, 5).life = CharacterLife::AwaitingRespawn { generation: 1 };
    assert!(activate(&mut engine, request(16, Ability::MortarBarrage), 2, 20).ok);
    assert_eq!(last_command(&engine)["decoded"]["accepted"], true);
    assert_eq!(order(&mut engine, 0, 1, 20)["decoded"]["accepted"], true);
    tick(&mut engine, &mut native, 21);
    let deploying = seen(&mut engine, 5);
    assert_eq!(deploying.squads[&16], (0b0000_0010, 0b1000_0010));
    assert_eq!(deploying.squads[&0], (0, 0b0001_0001));
    assert_eq!(deploying.platoons.len(), 8);
    assert_eq!(deploying.platoons[&4], 0b0010_1000);
    assert_eq!(deploying.companies[&1], (1, 1));
    assert_eq!(
        deploying,
        seen(&mut engine, 2),
        "as the players on the field"
    );

    // Someone joins while both run, and has not spawned yet.
    reserve_actor(&mut engine, 6, 0);
    actor_mut(&mut engine, 6).life = CharacterLife::AwaitingFirstSpawn;
    tick(&mut engine, &mut native, 22);
    assert_eq!(seen(&mut engine, 6), deploying);
    assert_eq!(seen(&mut engine, 5), Seen::default(), "nothing changed");
}
