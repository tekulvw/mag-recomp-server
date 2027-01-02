//! Authenticated operational Helo repair and ordered publication.
use super::*;
use crate::{
    manual_ground_repair_domination_tests::{add_peer, commit_packets, fixture},
    manual_ground_repair_tests::{repair, set_modifier},
    replication::CharacterPosition,
    spawn_progression::tests::ground_vehicle_runtime::ground_deploy_screen::client_ready,
};

const GRENADE: u32 = 0x1080_0002;
const HELO: u32 = 0x0280_0000;

fn helo_repair_fixture(team: u8) -> Engine<Vec<u8>> {
    let mut engine = fixture(0, team);
    crate::domination_structural_world::hospital_rocket_helo_damage::tests::install_helo_fixture(
        &mut engine,
        CharacterPosition {
            x: 2.,
            y: 2.,
            z: 1.,
        },
    );
    engine.active.as_mut().unwrap().helo_creation_sent = true;
    engine
}

fn repair_hull(engine: &Engine<Vec<u8>>) -> &crate::domination_helo_damage::HullDamage {
    &engine
        .domination_gameplay
        .as_ref()
        .unwrap()
        .state
        .helo
        .as_ref()
        .unwrap()
        .carriers[0]
        .damage
}

fn helo_wire_update(engine: &Engine<Vec<u8>>) -> Vec<u8> {
    crate::domination_helo_damage::damage_delta(
        0,
        Some(repair_hull(engine).state),
        Some(repair_hull(engine).wire),
        Duration::ZERO,
        engine.wire_profile,
    )
    .unwrap()
}

fn damage_helo(engine: &mut Engine<Vec<u8>>, hp: f32, attacker: u32) {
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
                    hp: 100. - hp,
                    attacker,
                    location_and_type: 0xa0,
                    source_object: GRENADE,
                    user_data: 0,
                },
            )
            .unwrap()
    );
}

#[test]
fn operational_helo_applies_each_delivered_native_repair_and_credits_work() {
    let mut engine = helo_repair_fixture(0);
    damage_helo(&mut engine, 80., u32::MAX);
    let mut expected_wire = repair_hull(&engine).wire;
    expected_wire.health_quarter_points = 388;
    let messages = repair(&mut engine, HELO, 2000, Transport::Tcp).unwrap();

    let hull = repair_hull(&engine);
    assert_eq!(hull.wire.health_quarter_points, 388);
    assert_eq!(hull.wire.last_source_object, GRENADE);
    assert_eq!(hull.wire.last_location_and_type, 0xa0);
    assert_eq!(hull.wire.last_attacker, u32::MAX);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.reward_statistics.get(&35), Some(&1));
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].payload_hex, "02040000012301");
    assert_eq!(actor.pending_shared.len(), 1);
    assert_eq!(
        actor.pending_shared[0],
        crate::domination_helo_damage::damage_delta(
            0,
            None,
            Some(expected_wire),
            Duration::from_millis(2000),
            engine.wire_profile,
        )
        .unwrap()
    );
    let rewards = engine.pending_reward_batch();
    assert_eq!(rewards.len(), 1);
    assert_eq!(rewards[0].frago, Some(true));

    // A second native request can arrive in the same bridge scheduling slice.
    let next_messages = repair(&mut engine, HELO, 2000, Transport::Tcp).unwrap();
    assert_eq!(repair_hull(&engine).wire.health_quarter_points, 400);
    assert_eq!(next_messages.len(), 1);
    assert_eq!(next_messages[0].payload_hex, "02040000012302");
    assert_eq!(engine.active.as_ref().unwrap().pending_shared.len(), 2);
    let rewards = engine.pending_reward_batch();
    assert_eq!(rewards.len(), 2);
    assert_ne!(rewards[0].reward_id, rewards[1].reward_id);
}

#[test]
fn operational_helo_repair_preserves_float_work_and_suppresses_friendly_attacker_credit() {
    let mut engine = helo_repair_fixture(0);
    damage_helo(&mut engine, 80., u32::MAX);
    set_modifier(&mut engine, -0.99264705);
    assert!(
        repair(&mut engine, HELO, 2000, Transport::Tcp)
            .unwrap()
            .is_empty()
    );
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(repair_hull(&engine).wire.health_quarter_points, 320);
    assert!(actor.repair_credit.carry > 0.);
    assert_eq!(actor.repair_credit.sequence, 1);
    assert_eq!(actor.pending_shared.len(), 1);
    assert!(engine.pending_reward_batch().is_empty());

    let mut engine = helo_repair_fixture(0);
    let waiting_peer = add_peer(&mut engine, 2, 0, 1);
    damage_helo(&mut engine, 80., 0x0380_0002);
    assert!(
        repair(&mut engine, HELO, 2000, Transport::Tcp)
            .unwrap()
            .is_empty()
    );
    assert_eq!(repair_hull(&engine).wire.health_quarter_points, 388);
    assert_eq!(repair_hull(&engine).wire.last_attacker, 0x0380_0002);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.repair_credit, repair_rewards::State::default());
    assert_eq!(actor.pending_shared.len(), 1);
    assert!(engine.peers[&waiting_peer].pending_shared.is_empty());
    assert!(engine.pending_reward_batch().is_empty());
}

#[test]
fn operational_helo_repair_rejected_record_preserves_damage_and_queues() {
    let mut engine = helo_repair_fixture(0);
    damage_helo(&mut engine, 80., u32::MAX);
    let before = helo_wire_update(&engine);
    let before_hp = repair_hull(&engine).health_hp();
    engine.max_log = engine.written;
    assert_eq!(
        repair(&mut engine, HELO, 2000, Transport::Tcp).err(),
        Some("log_limit_reached")
    );
    assert_eq!(helo_wire_update(&engine), before);
    assert_eq!(repair_hull(&engine).health_hp(), before_hp);
    assert!(engine.next_repair.is_empty());
    assert!(engine.pending_reward_batch().is_empty());
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.repair_credit, repair_rewards::State::default());
    assert!(actor.pending_shared.is_empty());
}

#[test]
fn operational_helo_repair_denies_ineligible_actor_target_and_transport() {
    use crate::{domination_helo::FlightState, replication::VehicleState};
    for (case, team, hp, target, transport) in [
        ("full", 0, 100., HELO, Transport::Tcp),
        ("enemy", 1, 80., HELO, Transport::Tcp),
        ("unknown", 0, 80., HELO | 4, Transport::Tcp),
        ("udp", 0, 80., HELO, Transport::Udp),
        ("missing_tool", 0, 80., HELO, Transport::Tcp),
        ("actor_creation", 0, 80., HELO, Transport::Tcp),
        ("mounted", 0, 80., HELO, Transport::Tcp),
        ("critical", 0, 80., HELO, Transport::Tcp),
        ("dormant", 0, 80., HELO, Transport::Tcp),
        ("missing_pose", 0, 80., HELO, Transport::Tcp),
        ("malformed_handle", 0, 80., HELO | 0x10000, Transport::Tcp),
    ] {
        let mut engine = helo_repair_fixture(team);
        if hp < 100. {
            damage_helo(&mut engine, hp, u32::MAX);
        }
        let actor = engine.active.as_mut().unwrap();
        let carrier = &mut engine
            .domination_gameplay
            .as_mut()
            .unwrap()
            .state
            .helo
            .as_mut()
            .unwrap()
            .carriers[0];
        match case {
            "missing_tool" => actor.observed_primary = None,
            "actor_creation" => actor.helo_creation_sent = false,
            "mounted" => {
                actor.helo_seat = Some(crate::domination_helo::PassengerSeat {
                    object_index: 0,
                    seat: 2,
                })
            }
            "critical" => carrier.damage.state = VehicleState::Critical,
            "dormant" => carrier.published_state = FlightState::Dormant,
            "missing_pose" => carrier.current_pose = None,
            _ => {}
        }
        let before = helo_wire_update(&engine);
        assert!(
            repair(&mut engine, target, 2000, transport)
                .unwrap()
                .is_empty(),
            "{case}"
        );
        assert_eq!(helo_wire_update(&engine), before, "{case}");
        assert!(engine.next_repair.is_empty(), "{case}");
        assert!(engine.pending_reward_batch().is_empty(), "{case}");
        assert!(
            engine.active.as_ref().unwrap().pending_shared.is_empty(),
            "{case}"
        );
    }
}

/// What a returning client is sent of a helicopter it missed damage of.
fn current_helo(engine: &Engine<Vec<u8>>, now_ms: u64) -> Vec<u8> {
    crate::domination_helo_damage::damage_delta(
        0,
        Some(repair_hull(engine).state),
        Some(repair_hull(engine).wire),
        Duration::from_millis(now_ms),
        engine.wire_profile,
    )
    .unwrap()
}

#[test]
fn helo_repairs_during_a_deploy_screen_arrive_once_with_the_current_health() {
    let mut engine = helo_repair_fixture(0);
    let away = add_peer(&mut engine, 1, 0, 0);
    let peer = engine.peers.get_mut(&away).unwrap();
    peer.helo_creation_sent = true;
    peer.ready_for_updates = false;
    peer.pending_shared.clear();
    damage_helo(&mut engine, 60., u32::MAX);
    repair(&mut engine, HELO, 2000, Transport::Tcp).unwrap();
    repair(&mut engine, HELO, 2000, Transport::Tcp).unwrap();
    assert!(engine.peers[&away].pending_shared.is_empty());

    let returning = engine.peers.remove(&away).unwrap();
    let repairer = engine.active.replace(returning).unwrap();
    engine
        .peers
        .insert(repairer.reservation.id.clone(), repairer);
    client_ready(&mut engine, true, 2500);
    let current = current_helo(&engine, 2500);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.pending_shared.len(), 1);
    assert_eq!(actor.pending_shared[0], current);
    client_ready(&mut engine, false, 2600);
    client_ready(&mut engine, true, 2700);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.pending_shared, [current]);
}

/// A death takes the helicopters from the client, which is sent the whole list
/// again. Until then a burning one must not fill its queue.
#[test]
fn a_dead_client_on_its_deploy_screen_is_not_sent_a_burning_helicopter() {
    use crate::replication::VehicleState::{Critical, Destroyed};

    // It may have been away before, while it still held the helicopters.
    for away_before in [false, true] {
        let mut engine = helo_repair_fixture(0);
        let hull = Some(repair_hull(&engine).wire);
        let now = Duration::from_millis(1800);
        let helo = |state| {
            crate::domination_helo_damage::damage_delta(0, state, hull, now, engine.wire_profile)
                .unwrap()
        };
        let (critical, burning, destroyed) =
            (helo(Some(Critical)), helo(None), helo(Some(Destroyed)));
        engine.active.as_mut().unwrap().pending_shared.clear();
        if away_before {
            // Before this life: a client with a living character is never away.
            let life = engine.active.as_ref().unwrap().life;
            client_ready(&mut engine, false, 1700);
            commit_packets(&mut engine, now, &[critical.clone(), burning.clone()]);
            let actor = engine.active.as_mut().unwrap();
            actor.ready_for_updates = true;
            actor.life = life;
        }

        let player = engine.active.as_ref().unwrap().reservation.player;
        let kill = crate::weapon_scavenge::tests::kill_self(player);
        crate::spawn_progression::dispatch(&mut engine, &kill, 1900).unwrap();
        let dead = engine.active.as_ref().unwrap();
        assert!(!dead.life.is_alive());
        assert!(!dead.helo_creation_sent);
        client_ready(&mut engine, false, 1950);
        let queued = engine.active.as_ref().unwrap().pending_shared.clone();
        assert_eq!(queued.contains(&critical), away_before);

        let packets = [critical.clone(), burning.clone(), burning, destroyed];
        commit_packets(&mut engine, now, &packets);
        let dead = engine.active.as_ref().unwrap();
        assert_eq!(dead.pending_shared, queued);

        // What it was sent before its death must not outlast the new list.
        client_ready(&mut engine, true, 2000);
        let mut expected = queued;
        if away_before {
            expected.push_back(current_helo(&engine, 2000));
        }
        assert_eq!(engine.active.as_ref().unwrap().pending_shared, expected);
    }
}

#[test]
fn vehicle_burnout_retired_damage_cannot_suppress_helo_repair_work() {
    let mut engine = helo_repair_fixture(0);
    add_peer(&mut engine, 2, 0, 1);
    damage_helo(&mut engine, 80., 0x0380_0002);
    engine.v212 = crate::dev_placement::tests::v212();
    engine.retire_vehicle_attacker(2);
    repair(&mut engine, HELO, 2000, Transport::Tcp).unwrap();
    assert_eq!(
        engine.active.as_ref().unwrap().reward_statistics.get(&35),
        Some(&1)
    );
}
