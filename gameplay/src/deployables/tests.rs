use super::*;
use crate::{
    human_kill_reward_tests::victim,
    protocol_v212::{OptIn, live::Dialect, live_objects},
    spawn_progression::dispatch,
    static_world_frags::tests::{place, place_victim, sabotage, same_team},
};

type World = Engine<Vec<u8>>;
fn ms(t: u64) -> Duration {
    Duration::from_millis(t)
}
fn rule(kind: Kind) -> Rule {
    Rule {
        kind,
        token: 123,
        count: 2,
        threshold: 11.,
        shoot_radius: 0.25,
        radius: 5.,
        speed: 0.2,
        height: 2.,
        trigger_cos: if kind == Kind::Personnel { 0.9 } else { -1. },
        blast_cos: if kind == Kind::Personnel { 0.7 } else { -1. },
        close: 0.5,
        blast: Blast {
            half_radius_m: 4.,
            outer_radius_m: 8.,
            material_penetration: 1.,
            character_hp: 35.,
            vehicle_hp: 100.,
            objective_hp: 0.,
        },
    }
}
fn world(wall: Option<f32>) -> World {
    let mut e = sabotage(wall, 0.);
    e.v212 = Some(Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        Default::default(),
    ));
    let a = e.active.as_mut().unwrap();
    place(a, [100., 3., 99.]);
    let kit = &mut a.spawned_loadout.as_mut().unwrap().inventories[0];
    kit.slots[4] = Some(44);
    kit.slots[5] = Some(45);
    kit.slots[7] = Some(REMOTE);
    let f = a.reservation.character.faction;
    e.enable_deployables(Catalog(BTreeMap::from([
        ((f, 44), rule(Kind::Personnel)),
        ((f, 45), rule(Kind::Vehicle)),
        ((f, REMOTE), rule(Kind::Remote)),
    ])));
    e
}
fn wire(player: u16, gear: u8, z: f32, profile: WireProfile) -> Vec<u8> {
    let mut b = BitWriter::with_profile(profile);
    b.write(0x0222, 16).unwrap();
    for x in [100., 3.1, z, 0., 0., 0., 1., 0., 0., 0.] {
        b.write(x.to_bits(), 32).unwrap()
    }
    for (v, n) in [
        (u32::from(gear), 8),
        (0, 10),
        (u32::MAX, 32),
        (0x0380_0000 | u32::from(player), 32),
        (u32::from(player), 16),
        (0, 16),
        (0, 6),
    ] {
        b.write(v, n).unwrap()
    }
    b.finish()
}
fn fire(e: &mut World, gear: u8, z: f32, t: u64) {
    let player = e.active.as_ref().unwrap().reservation.player;
    let bytes = wire(player, gear, z, e.wire_profile);
    let crate::protocol_v212::live::Inbound::Forward(v) = e.v212.unwrap().inbound(&bytes).unwrap()
    else {
        panic!()
    };
    dispatch(e, &v, t).unwrap();
}
fn state(e: &World) -> &State {
    e.deployables.as_ref().unwrap()
}
fn logs(e: &World) -> String {
    String::from_utf8_lossy(&e.writer).into_owned()
}
fn planted(gear: u8, wall: Option<f32>) -> World {
    let mut e = world(wall);
    fire(&mut e, gear, 100., 1000);
    assert_eq!(state(&e).live.len(), 1, "{}", logs(&e));
    e.tick_deployables(ms(1000), 1).unwrap();
    e
}

#[test]
fn disabled_and_invalid_configurations() {
    let e = world(None);
    for off in [None, Some("0")] {
        assert!(
            Catalog::load(off, &e.item_catalog, false)
                .unwrap()
                .is_none()
        )
    }
    for value in ["1", "mines+c4", "yes"] {
        assert!(Catalog::load(Some(value), &e.item_catalog, false).is_err())
    }
    assert!(Catalog::load(Some("1"), &e.item_catalog, true).is_err());
}
#[test]
fn placement_ownership_reach_and_life_limit() {
    let mut e = world(None);
    let mut foreign = wire(42, 4, 100., e.wire_profile);
    foreign[1] = 0x10;
    dispatch(&mut e, &foreign, 1000).unwrap();
    fire(&mut e, 4, 115., 1100);
    assert!(state(&e).live.is_empty());
    fire(&mut e, 4, 100., 1200);
    fire(&mut e, 4, 100., 1201);
    assert_eq!(state(&e).live.len(), 1);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 2300);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 3400);
    assert_eq!(state(&e).live.len(), 2);
    assert!(logs(&e).contains("mine_stock_exhausted"));
    e.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 4 };
    e.tick_deployables(ms(3500), 1).unwrap();
    assert!(state(&e).live.is_empty());
}
#[test]
fn late_join_and_recovery_replay_native_objects() {
    let mut e = planted(4, None);
    let id = victim(&e).allocation_sequence;
    e.deployables.as_mut().unwrap().recipients.remove(&id);
    e.tick_deployables(ms(1300), 1).unwrap();
    assert_eq!(state(&e).recipients[&id][&0], ms(1000));
    let creation = victim(&e).pending_shared.back().unwrap().clone();
    dispatch(&mut e, &[2, 0x39, 0, 0], 1400).unwrap();
    e.tick_deployables(ms(1400), 1).unwrap();
    assert!(state(&e).live.is_empty());
    assert_eq!(state(&e).spent.values().sum::<u8>(), 0);
    let removal = victim(&e).pending_shared.back().unwrap().clone();
    assert!(creation.len() > removal.len());
    for packet in [creation, removal] {
        let map = live_objects::IndexMap::default();
        let done = live_objects::to_v212(&packet, 1, u32::MAX, &map);
        assert!(done.notes.is_empty());
        assert_eq!(
            live_objects::to_v1(&done.bytes, 1, &map).unwrap().bytes,
            packet
        );
    }
}
#[test]
fn moving_enemy_arms_then_takes_one_directional_blast() {
    let mut e = planted(4, None);
    place_victim(&mut e, [100., 3., 102.]);
    e.tick_deployables(ms(1299), 1).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    e.tick_deployables(ms(1300), 1).unwrap();
    let health = victim(&e).last_damage.health_quarter_points;
    assert!(health < 400, "{}", logs(&e));
    assert_eq!(
        e.active.as_ref().unwrap().last_damage.health_quarter_points,
        400
    );
    assert!(state(&e).live.is_empty());
    e.tick_deployables(ms(1700), 1).unwrap();
    assert_eq!(victim(&e).last_damage.health_quarter_points, health);
}
#[test]
fn stationary_friend_behind_cover_and_wrong_trigger_do_not_set_off_mines() {
    for (gear, wall, same, z) in [
        (4, None, false, 103.),
        (4, None, true, 102.),
        (4, None, false, 97.),
        (4, Some(101.), false, 102.),
        (5, None, false, 102.),
        (7, None, false, 102.),
    ] {
        let mut e = world(wall);
        if same {
            same_team(&mut e)
        }
        fire(&mut e, gear, 100., 1000);
        e.tick_deployables(ms(1000), 1).unwrap();
        place_victim(&mut e, [100., 3., z]);
        e.tick_deployables(ms(1400), 1).unwrap();
        assert_eq!(state(&e).live.len(), 1, "{}", logs(&e));
    }
}
#[test]
fn remote_requires_armed_owned_gear_and_applies_cover() {
    for wall in [None, Some(101.)] {
        let mut e = planted(7, wall);
        for (stamp, gear) in [(1100, 7), (1400, 4)] {
            dispatch(&mut e, &[2, 0x38, gear], stamp).unwrap();
            assert!(!state(&e).live[&0].fired);
        }
        dispatch(&mut e, &[2, 0x38, 7], 1600).unwrap();
        assert!(state(&e).live[&0].fired);
        e.tick_deployables(ms(1650), 1).unwrap();
        assert_eq!(
            victim(&e).last_damage.health_quarter_points < 400,
            wall.is_none(),
            "{}",
            logs(&e)
        );
        assert!(state(&e).live.is_empty());
    }
}
#[test]
fn released_owner_and_old_round_retire_without_credit() {
    for leave in [true, false] {
        let mut e = planted(4, None);
        if leave {
            e.active = None
        } else {
            e.round_number += 1
        }
        e.tick_deployables(ms(1400), 1).unwrap();
        assert!(state(&e).live.is_empty());
        assert!(!logs(&e).contains("deployable_blast"));
    }
}

#[test]
fn lethal_mine_credits_its_planter_once() {
    let mut e = planted(4, None);
    e.deployables
        .as_mut()
        .unwrap()
        .live
        .get_mut(&0)
        .unwrap()
        .rule
        .blast
        .character_hp = 500.;
    place_victim(&mut e, [100., 3., 102.]);
    for t in [1400, 1700] {
        e.tick_deployables(ms(t), 1).unwrap();
    }
    let hit = victim(&e).last_damage;
    assert_eq!(hit.health_quarter_points, 0, "{}", logs(&e));
    assert_eq!(hit.last_attacker, 0x0380_0001);
    assert_eq!(hit.last_source_object, 0x0480_0000);
    let kills: Vec<_> = e
        .pending_reward_batch()
        .into_iter()
        .filter(|r| r.kind == crate::progression::RewardKind::EnemyKilled)
        .collect();
    assert_eq!(kills.len(), 1, "{}", logs(&e));
    assert_eq!(kills[0].player_id, 1);
}

#[test]
fn shots_need_an_equipped_firearm_and_accumulate_authored_damage() {
    use crate::human_kill_reward_tests::{
        combat_fixture_documents, finish_combat_fixture, native_hit, synthetic_blast_rules,
    };
    let mut e = planted(4, None);
    let (raw, mut metadata) = combat_fixture_documents(true, 0., 0., None, false, false);
    metadata["bullets"]["2"]["damage"]["mine"] = json!(6.);
    e.item_catalog = finish_combat_fixture(
        ItemCatalog::from_value_for_application(raw, synthetic_blast_rules(), 20231).unwrap(),
        &metadata,
    );
    let mut hit = native_hit(0x0480_0000, 1);
    dispatch(&mut e, &hit, 1300).unwrap();
    assert_eq!(state(&e).live[&0].damage, 0.);
    hit[17..21].copy_from_slice(&4f32.to_be_bytes()); // muzzle above the synthetic floor
    hit[25..29].copy_from_slice(&100f32.to_be_bytes());
    dispatch(&mut e, &hit, 1500).unwrap();
    assert_eq!(state(&e).live[&0].damage, 6., "{}", logs(&e));
    hit[8] = 2;
    dispatch(&mut e, &hit, 1800).unwrap();
    assert!(state(&e).live[&0].fired);
    e.tick_deployables(ms(1850), 1).unwrap();
    assert!(logs(&e).contains("deployable_blast"));
}

#[test]
fn enemy_disarm_is_range_checked_and_does_not_refund_the_owner() {
    let mut e = planted(4, None);
    let peer = e.peers.remove("synthetic-reservation-0000").unwrap();
    let owner = e.active.replace(peer).unwrap();
    e.peers.insert(owner.reservation.id.clone(), owner);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1200).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    place(e.active.as_mut().unwrap(), [100., 3., 101.]);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1450).unwrap();
    assert!(state(&e).live.is_empty());
    assert_eq!(state(&e).spent.values().sum::<u8>(), 1);
}

fn seed(e: &mut World, kind: Kind, origin: Point) {
    let a = e.active.as_ref().unwrap();
    let mut m = state(&planted(4, None)).live[&0].clone();
    m.source.allocation_sequence = a.allocation_sequence;
    m.source.reservation = a.reservation.id.clone();
    m.source.player = a.reservation.player;
    m.source.character_id = a.reservation.character.character_id;
    m.source.team = a.team();
    m.source.world = a.reservation.world;
    m.source.match_id = a.reward_match_id.clone();
    m.source.life_generation = a.life.damage_health().unwrap().0;
    m.source.round = e.round_number;
    m.squad = a.squad_catalog.squad_index();
    m.rule = rule(kind);
    m.origin = origin;
    e.enable_deployables(Catalog::default());
    e.deployables.as_mut().unwrap().live.insert(0, m);
}
#[test]
fn registered_enemy_bot_triggers_and_takes_damage() {
    let (mut e, target, feet) = crate::static_world_frags::tests::bot_blast_fixture();
    seed(
        &mut e,
        Kind::Personnel,
        [feet[0], feet[1] + 0.08, feet[2] - 1.],
    );
    // A prior sample a metre farther away establishes the approach.
    let s = e.deployables.as_mut().unwrap();
    s.sampled = Some(ms(1000));
    s.previous.insert(
        (
            0x0300_0000 | u32::from(target.object_index),
            target.generation,
        ),
        [feet[0], feet[1], feet[2] + 1.],
    );
    e.tick_deployables(ms(1400), 1).unwrap();
    assert!(
        e.bot_registry.bots[&target.object_index].health < 400,
        "{}",
        logs(&e)
    );
}
#[test]
fn moving_enemy_apc_triggers_classified_ground_blast() {
    use crate::domination_structural_world::acquisition_frag_ground_damage::domination_tests;
    let mut e = domination_tests::fixture(0, 1, true);
    e.match_started = true;
    seed(&mut e, Kind::Vehicle, [2., 2., 4.]);
    e.tick_deployables(ms(1000), 1).unwrap();
    let ground = e.ground_runtime.as_mut().unwrap();
    let v = ground.get(0).unwrap();
    let before = v.health_quarter_points;
    let mut pose = v.pose;
    pose.position.z += 0.5;
    ground.force_pose(v.key, pose).unwrap();
    e.tick_deployables(ms(1400), 1).unwrap();
    let hit = e.ground_runtime.as_ref().unwrap().get(0).unwrap();
    assert!(hit.health_quarter_points < before, "{}", logs(&e));
    assert_eq!(hit.last_attacker, 0x0380_0000);
}

#[test]
fn remote_command_survives_the_real_1793_event_adapter_and_checks_the_sender() {
    use crate::weapon_scavenge::tests::request;
    let mut e = world(None);
    let bytes = wire(1, 7, 100., e.wire_profile);
    let ack = e.handle(request(1, &bytes), ms(1000), 1);
    assert!(ack.ok, "{:?}", ack.error);
    assert_eq!(state(&e).live.len(), 1);
    for (sender, bytes) in [(0, &[2, 0x38, 7][..]), (1, &[2, 0x38, 7, 0][..])] {
        let ack = e.handle(request(sender, bytes), ms(1500), 1);
        assert!(ack.ok, "{:?}", ack.error);
        assert!(!state(&e).live[&0].fired);
    }
    let ack = e.handle(request(1, &[2, 0x38, 7]), ms(1700), 1);
    assert!(ack.ok, "{:?}", ack.error);
    assert!(state(&e).live[&0].fired);
}
#[test]
fn a_1740_world_never_uses_the_installed_1793_rules() {
    let mut e = world(None);
    e.v212 = None;
    let mut bytes = wire(1, 4, 100., e.wire_profile);
    bytes[1] = 0x10;
    dispatch(&mut e, &bytes, 1000).unwrap();
    assert!(state(&e).live.is_empty());
    assert!(!logs(&e).contains("\"op\":\"deployable\""));
}
#[test]
fn friendly_fire_zero_spares_a_teammate_inside_a_remote_blast() {
    let mut e = world(None);
    same_team(&mut e);
    fire(&mut e, 7, 100., 1000);
    dispatch(&mut e, &[2, 0x38, 7], 1400).unwrap();
    e.tick_deployables(ms(1500), 1).unwrap();
    assert!(logs(&e).contains("deployable_blast"));
    assert_eq!(victim(&e).last_damage.health_quarter_points, 400);
}
