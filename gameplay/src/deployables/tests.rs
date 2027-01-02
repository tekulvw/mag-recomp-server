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
    a.spawn_inventory_index = Some(0);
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
    indexed_wire(player, player, 0, gear, z, profile)
}

fn indexed_wire(
    player: u16,
    client: u16,
    slot: u16,
    gear: u8,
    z: f32,
    profile: WireProfile,
) -> Vec<u8> {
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
        (u32::from(client), 16),
        (u32::from(slot), 16),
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
    assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
    fire(&mut e, 4, 115., 1100);
    assert!(state(&e).live.is_empty());
    e.drain_shared(Vec::new(), 1).unwrap();
    fire(&mut e, 4, 100., 1200);
    fire(&mut e, 4, 100., 1201);
    assert_eq!(e.active.as_ref().unwrap().pending_shared.len(), 1);
    assert_eq!(state(&e).live.len(), 1);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 2300);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 3400);
    assert_eq!(state(&e).live.len(), 2);
    assert!(logs(&e).contains("mine_stock_exhausted"));
    e.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 4 };
    e.tick_deployables(ms(3500), 1).unwrap();
    assert_eq!(state(&e).live.len(), 2);
}
fn detector(e: &mut World) {
    e.active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[0]
        .slots[5] = Some(7);
}
#[test]
fn late_join_and_disarm_replay_native_objects() {
    let mut e = planted(4, None);
    let id = victim(&e).allocation_sequence;
    e.deployables.as_mut().unwrap().recipients.remove(&id);
    e.tick_deployables(ms(1300), 1).unwrap();
    assert_eq!(state(&e).recipients[&id].known[&0], (1, false));
    let creation = victim(&e).pending_shared.back().unwrap().clone();
    detector(&mut e);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1400).unwrap();
    e.tick_deployables(ms(1400), 1).unwrap();
    assert!(state(&e).live.is_empty());
    assert_eq!(state(&e).spent.values().sum::<u8>(), 1);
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
    assert!(state(&e).live[&0].fired);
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
        assert!(state(&e).live[&0].fired);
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

fn shooting_fixture() -> (World, Vec<u8>) {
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
    (e, native_hit(0x0480_0000, 1))
}

#[test]
fn shots_by_another_friendly_cannot_damage_the_mine() {
    let (mut e, mut hit) = shooting_fixture();
    hit[17..21].copy_from_slice(&4f32.to_be_bytes());
    hit[25..29].copy_from_slice(&100f32.to_be_bytes());
    let peer = victim(&e);
    let mut m = state(&e).live[&0].clone();
    m.source.allocation_sequence = peer.allocation_sequence;
    m.source.reservation = peer.reservation.id.clone();
    m.source.player = peer.reservation.player;
    m.source.team = peer.team();
    m.source.character_id = peer.reservation.character.character_id;
    m.source.match_id = peer.reward_match_id.clone();
    m.spawn_index = peer.spawn_inventory_index;
    let original = e.active.as_ref().unwrap().squad_catalog.clone();
    same_team(&mut e);
    e.deployables.as_mut().unwrap().live.insert(0, m);
    dispatch(&mut e, &hit, 1500).unwrap();
    assert_eq!(state(&e).live[&0].damage, 0.);
    assert!(logs(&e).contains("mine_friendly_hit"));
    e.active.as_mut().unwrap().squad_catalog = original;
    dispatch(&mut e, &hit, 1600).unwrap();
    assert_eq!(state(&e).live[&0].damage, 6.);
    dispatch(&mut e, &hit, 1601).unwrap();
    e.tick_deployables(ms(1700), 1).unwrap();
    assert_eq!(
        state(&e).live[&0].source.player,
        victim(&e).reservation.player
    );
    assert!(logs(&e).contains("deployable_blast"));
}

#[test]
fn shots_need_an_equipped_firearm_and_accumulate_authored_damage() {
    let (mut e, mut hit) = shooting_fixture();
    dispatch(&mut e, &hit, 1300).unwrap();
    assert_eq!(state(&e).live[&0].damage, 0.);
    hit[17..21].copy_from_slice(&4f32.to_be_bytes()); // muzzle above the synthetic floor
    hit[25..29].copy_from_slice(&100f32.to_be_bytes());
    dispatch(&mut e, &hit, 1500).unwrap();
    assert_eq!(state(&e).live[&0].damage, 6., "{}", logs(&e));
    hit[8] = 2;
    dispatch(&mut e, &hit, 1501).unwrap();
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
    detector(&mut e);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1200).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    e.active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[0]
        .slots[5] = None;
    place(e.active.as_mut().unwrap(), [100., 3., 101.]);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1300).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    detector(&mut e);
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
    m.spawn_index = a.spawn_inventory_index;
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
fn placement_is_exclusive_to_enabled_1793_and_otherwise_reaches_grenade_handler() {
    for (retail, enabled) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut e = world(None);
        if !retail {
            e.v212 = None;
        }
        if !enabled {
            e.deployables = None;
        }
        let mut bytes = wire(1, 4, 100., e.wire_profile);
        bytes[1] = 0x10;
        dispatch(&mut e, &bytes, 1000).unwrap();
        if retail && enabled {
            assert_eq!(state(&e).live.len(), 1);
            assert!(!logs(&e).contains("unsupported_projectile_item_or_slot"));
        } else {
            assert!(logs(&e).contains("unsupported_projectile_item_or_slot"));
            assert!(!logs(&e).contains("\"op\":\"deployable\""));
        }
    }
}

#[test]
fn supply_pulse_restores_finite_stock_without_retiring_active_mines() {
    let mut e = planted(4, None);
    let (catalog, supply) =
        crate::human_static_resupply::tests::sabotage_supply_at([100., 3., 99.]);
    e.profile_static_resupply = Some(catalog);
    dispatch(&mut e, &supply(0), 1100).unwrap();
    e.tick_human_static_resupply(ms(2099), 1).unwrap();
    assert_eq!(state(&e).spent.values().sum::<u8>(), 1);
    e.tick_human_static_resupply(ms(2100), 1).unwrap();
    assert_eq!(state(&e).spent.values().sum::<u8>(), 0);
    assert_eq!(state(&e).live.len(), 1);
    for t in [2400, 3500] {
        e.active.as_mut().unwrap().pending_shared.clear();
        fire(&mut e, 4, 100., t);
    }
    assert_eq!(state(&e).live.keys().copied().collect::<Vec<_>>(), [1, 2]);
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

fn deny_ten(e: &mut World) {
    for i in 0..10 {
        let t = 1000 + i * 100;
        fire(e, 4, 150., t);
        let a = e.active.as_ref().unwrap();
        let removal = crate::projectile_replication::ProjectileRemoval {
            slot: 0,
            object_index: a.reservation.player,
        }
        .encode_with_profile(1, t as u32, e.wire_profile)
        .unwrap();
        assert_eq!(a.pending_shared.back(), Some(&removal), "denial {i}");
        assert!(
            e.peers
                .values()
                .all(|p| !p.pending_shared.contains(&removal))
        );
        e.drain_shared(Vec::new(), 1).unwrap();
    }
    assert!(state(e).live.is_empty());
}

#[test]
fn ten_denials_return_the_owner_slot_for_frag_and_launcher() {
    use crate::infantry_rocket_runtime::tests as rockets;
    let mut e = world(None);
    deny_ten(&mut e);
    e.active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[0]
        .slots[4] = Some(4);
    fire(&mut e, 4, 100., 3000);
    assert!(
        e.active.as_ref().unwrap().projectiles.get(0).is_some(),
        "{}",
        logs(&e)
    );

    let mut launcher = rockets::fixture();
    launcher.v212 = e.v212;
    let a = launcher.active.as_mut().unwrap();
    a.spawned_loadout.as_mut().unwrap().inventories[0].slots[4] = Some(44);
    let faction = a.reservation.character.faction;
    launcher.enable_deployables(Catalog(BTreeMap::from([(
        (faction, 44),
        rule(Kind::Personnel),
    )])));
    deny_ten(&mut launcher);
    rockets::launch(&mut launcher, 0, 511, 3000);
    fire(&mut launcher, 4, 150., 3200);
    assert!(
        launcher
            .active
            .as_ref()
            .unwrap()
            .infantry_rocket_state
            .occupies(0)
    );
    assert!(!launcher.projectile_cleanup_pending(launcher.active.as_ref().unwrap(), 0));
}

#[test]
fn standing_release_projects_to_nearby_visible_floor() {
    let mut e = world(None);
    let mut bytes = wire(1, 4, 100., e.wire_profile);
    bytes[1] = 0x10;
    bytes[6..10].copy_from_slice(&4.8f32.to_be_bytes());
    dispatch(&mut e, &bytes, 1000).unwrap();
    assert_eq!(state(&e).live[&0].origin, [100., 3.08, 100.]);
}

#[test]
fn downed_revived_dead_and_same_loadout_owner_keeps_mines() {
    let mut e = planted(4, None);
    for (t, life) in [
        (
            1100,
            CharacterLife::Incapacitated {
                generation: 4,
                downed: crate::incapacitation::Downed {
                    deadline: ms(9000),
                    accumulated_damage_hp: 0.,
                },
            },
        ),
        (
            1200,
            CharacterLife::Alive {
                generation: 4,
                health_quarter_points: 300,
            },
        ),
        (1300, CharacterLife::AwaitingRespawn { generation: 4 }),
        (
            1400,
            CharacterLife::Alive {
                generation: 5,
                health_quarter_points: 400,
            },
        ),
    ] {
        e.active.as_mut().unwrap().life = life;
        e.tick_deployables(ms(t), 1).unwrap();
        assert_eq!(state(&e).live.len(), 1, "{t}");
    }
    assert!(state(&e).spent.is_empty());
    let a = e.active.as_mut().unwrap();
    a.current_inventory_handle.as_mut().unwrap().inventory_index = 1;
    a.spawn_inventory_index = Some(1);
    a.life = CharacterLife::Alive {
        generation: 6,
        health_quarter_points: 400,
    };
    e.tick_deployables(ms(1600), 1).unwrap();
    assert!(state(&e).live.is_empty());
}

#[test]
fn fresh_life_replaces_oldest_at_active_limit() {
    let mut e = world(None);
    // Force the oldest entry to have the largest index.
    e.deployables.as_mut().unwrap().cursor = CAP - 1;
    fire(&mut e, 4, 100., 1000);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 2100);
    let a = e.active.as_mut().unwrap();
    a.life = CharacterLife::Alive {
        generation: 5,
        health_quarter_points: 400,
    };
    a.pending_shared.clear();
    e.tick_deployables(ms(2500), 1).unwrap();
    fire(&mut e, 4, 100., 3200);
    assert_eq!(state(&e).live.keys().copied().collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn no_detector_no_owner_pickup() {
    let mut e = planted(4, None);
    dispatch(&mut e, &[2, 0x39, 0, 0], 1200).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    assert_eq!(state(&e).spent.values().sum::<u8>(), 1);
}

#[test]
fn loading_and_full_recipients_cannot_block_a_blast() {
    let mut e = world(None);
    let a = e.active.as_mut().unwrap();
    a.pending_shared.clear();
    a.ready_for_updates = false;
    seed(&mut e, Kind::Personnel, [100., 3.08, 100.]);
    e.tick_deployables(ms(1000), 1).unwrap();
    let a = e.active.as_mut().unwrap();
    assert!(a.pending_shared.is_empty());
    a.ready_for_updates = true;
    a.shared_queue_limit = 4;
    a.queue_shared(vec![1]);
    e.tick_deployables(ms(1100), 1).unwrap();
    let a = e.active.as_mut().unwrap();
    assert_eq!(a.pending_shared.len(), 1);
    for _ in 0..3 {
        a.queue_shared(vec![1]);
    }
    place_victim(&mut e, [100., 3., 102.]);
    e.tick_deployables(ms(1300), 1).unwrap();
    assert!(
        victim(&e).last_damage.health_quarter_points < 400,
        "{}",
        logs(&e)
    );
    assert!(logs(&e).contains("deployable_blast"));
}

#[test]
fn exploded_index_and_visual_survive_two_seconds() {
    let mut e = planted(4, None);
    place_victim(&mut e, [100., 3., 102.]);
    e.tick_deployables(ms(1300), 1).unwrap();
    let explosion = state(&e).live[&0]
        .packet(2, ms(1300), e.wire_profile)
        .unwrap();
    assert_eq!(victim(&e).pending_shared.back(), Some(&explosion));
    e.tick_deployables(ms(3299), 1).unwrap();
    assert!(state(&e).live.contains_key(&0));
    assert_eq!(victim(&e).pending_shared.back(), Some(&explosion));
    e.tick_deployables(ms(3300), 1).unwrap();
    assert!(state(&e).live.is_empty());
    assert_eq!(
        victim(&e).pending_shared.back(),
        Some(&tick::inactive(0, ms(3300), e.wire_profile).unwrap())
    );
    assert_eq!(logs(&e).matches("deployable_blast").count(), 1);
}

#[test]
fn vehicle_sweeps_across_three_metre_trigger() {
    use crate::domination_structural_world::acquisition_frag_ground_damage::domination_tests;
    let mut e = domination_tests::fixture(0, 1, true);
    e.match_started = true;
    let starting_ground = e.ground_runtime.clone();
    for (speed, offset) in [(20., 3.), (25., 3.75)]
        .into_iter()
        .chain((0..12).map(|i| (40., i as f32)))
    {
        e.ground_runtime = starting_ground.clone();
        e.writer.clear();
        let v = e.ground_runtime.as_ref().unwrap().get(0).unwrap();
        let (key, mut pose) = (v.key, v.pose);
        let mut origin = point(pose.position);
        origin[2] += offset;
        origin[0] += 0.5;
        seed(&mut e, Kind::Vehicle, origin);
        e.deployables
            .as_mut()
            .unwrap()
            .live
            .get_mut(&0)
            .unwrap()
            .rule
            .radius = 3.;
        let ground = e.ground_runtime.as_mut().unwrap();
        let other = ground.get(1).unwrap();
        let mut alongside = pose;
        alongside.position.x += 4.;
        ground.force_pose(other.key, alongside).unwrap();
        e.tick_deployables(ms(1000), 1).unwrap();
        alongside.position.z += speed * 0.3 + 10.;
        let ground = e.ground_runtime.as_mut().unwrap();
        ground
            .force_pose(ground.get(1).unwrap().key, alongside)
            .unwrap();
        pose.position.z += speed * 0.3;
        e.ground_runtime
            .as_mut()
            .unwrap()
            .force_pose(key, pose)
            .unwrap();
        // Also exercise contact retention across a deferred blast.
        if offset == 0. {
            e.tick_mines(ms(1300), 1, 0).unwrap();
            assert!(state(&e).live[&0].fired);
            assert!(state(&e).live[&0].exploded.is_none());
        }
        e.tick_deployables(ms(1301), 1).unwrap();
        let ground = e.ground_runtime.as_ref().unwrap();
        assert_eq!(ground.get(1).unwrap().health_quarter_points, 600);
        let vehicle = ground.get(0).unwrap();
        assert_eq!(vehicle.pose, pose);
        assert!(
            vehicle.health_quarter_points < 600,
            "{speed} m/s offset {offset} {}",
            logs(&e)
        );
        let blast: Value = logs(&e)
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|r| r["op"] == "deployable_blast")
            .unwrap();
        let expected = crate::armor::native_radial_scale(0.5, 4., 8.).unwrap();
        assert_eq!(blast["ground"][0]["radial_scale"], json!(expected));
    }
}

#[test]
fn squad_move_and_scavenge_keep_a_mine_but_team_change_retires_it() {
    let mut e = planted(4, None);
    let a = e.active.as_mut().unwrap();
    a.squad_catalog = std::sync::Arc::new(a.squad_catalog.for_squad(17).unwrap());
    a.current_inventory_handle.as_mut().unwrap().inventory_index =
        crate::replication::SINGLE_INVENTORY_INDEX;
    e.tick_deployables(ms(1100), 1).unwrap();
    assert_eq!(state(&e).live.len(), 1);
    same_team(&mut e);
    e.tick_deployables(ms(1200), 1).unwrap();
    assert!(state(&e).live.is_empty());
}

#[test]
fn mine_still_damages_an_enemy_after_planter_death() {
    let mut e = planted(4, None);
    e.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 4 };
    place_victim(&mut e, [100., 3., 102.]);
    e.tick_deployables(ms(1300), 1).unwrap();
    let hit = victim(&e).last_damage;
    assert!(hit.health_quarter_points < 400);
    assert_eq!(hit.last_attacker, 0x0380_0001);
}

#[test]
fn loading_peer_catches_up_once_without_republishing_to_the_owner() {
    let mut e = world(None);
    let peer = e.peers.values_mut().next().unwrap();
    let id = peer.allocation_sequence;
    peer.ready_for_updates = false;
    fire(&mut e, 4, 100., 1000);
    e.tick_deployables(ms(1000), 1).unwrap();
    assert!(victim(&e).pending_shared.is_empty());
    assert_eq!(state(&e).pending.keys().copied().collect::<Vec<_>>(), [id]);
    e.active.as_mut().unwrap().pending_shared.clear();
    e.peers.values_mut().next().unwrap().ready_for_updates = true;
    e.tick_deployables(ms(1100), 1).unwrap();
    assert_eq!(victim(&e).pending_shared.len(), 1);
    assert!(state(&e).pending.is_empty());
    e.tick_deployables(ms(1200), 1).unwrap();
    assert_eq!(victim(&e).pending_shared.len(), 1);
    assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
}

#[test]
fn family_five_creation_keeps_its_compressed_position() {
    let e = world(None);
    let raw = crate::smoke_volume_replication::VolumeCreation {
        object_index: 3,
        position: CharacterPosition {
            x: 12.25,
            y: -1.5,
            z: 22.,
        },
    }
    .encode_with_profile(1, 2000, e.wire_profile)
    .unwrap();
    let map = live_objects::IndexMap::default();
    let converted = live_objects::to_v212(&raw, 1, u32::MAX, &map);
    assert!(converted.notes.is_empty());
    assert_eq!(
        live_objects::to_v1(&converted.bytes, 1, &map)
            .unwrap()
            .bytes,
        raw
    );
}

#[test]
fn world_limit_reuses_oldest_untriggered_after_sending_inactive() {
    let mut e = planted(5, None);
    let peer = victim(&e).allocation_sequence;
    let s = e.deployables.as_mut().unwrap();
    let template = s.live[&0].clone();
    s.last_serial = u64::from(CAP);
    for i in 0..CAP {
        let mut m = template.clone();
        m.source.projectile_id |= u32::from(i);
        m.serial = u64::from(CAP - i);
        m.fired = i >= CAP - 2;
        m.exploded = (i == CAP - 1).then_some(ms(1800));
        s.recipients
            .get_mut(&peer)
            .unwrap()
            .known
            .insert(i, (m.serial, m.exploded.is_some()));
        s.live.insert(i, m);
    }
    e.active.as_mut().unwrap().pending_shared.clear();
    e.peers.values_mut().next().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 2100);
    let reused = CAP - 3;
    assert_eq!(state(&e).live.len(), 256);
    assert_eq!(state(&e).live[&reused].rule.kind, Kind::Personnel);
    assert!(state(&e).live[&(CAP - 2)].fired);
    assert_eq!(state(&e).live[&(CAP - 1)].exploded, Some(ms(1800)));
    e.tick_deployables(ms(2100), 1).unwrap();
    let packets = &victim(&e).pending_shared;
    // A previously triggered mine can queue character damage before the
    // replica pass. The two updates for the reused slot must stay ordered.
    let inactive = tick::inactive(reused, ms(2100), e.wire_profile).unwrap();
    let removal = packets.iter().position(|p| p == &inactive).unwrap();
    assert_eq!(
        packets[removal + 1],
        state(&e).live[&reused]
            .packet(0, ms(2100), e.wire_profile)
            .unwrap()
    );
}

#[test]
fn full_pool_of_pending_blasts_refuses_without_spending() {
    let mut e = planted(5, None);
    let s = e.deployables.as_mut().unwrap();
    let template = s.live[&0].clone();
    for i in 0..CAP {
        let mut m = template.clone();
        m.source.projectile_id |= u32::from(i);
        m.fired = true;
        s.live.insert(i, m);
    }
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 2100);
    assert!(logs(&e).contains("mine_pool_full"));
    assert_eq!(state(&e).spent.values().sum::<u8>(), 1);
}

fn gate(e: &mut World, z: f64) {
    use crate::domination_structural_world::acquisition_frag_ground_damage::domination_tests;
    let d = e.domination_gameplay.get_or_insert_with(|| {
        domination_tests::fixture(0, 1, true)
            .domination_gameplay
            .unwrap()
    });
    d.state.filter_rows[collision::PROJECTILE_QUERY_LAYER] = (1 << 9) | 1;
    let mesh = collision::CollisionWorld::from_bytes(&serde_json::to_vec(&json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic","build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":[]},
        "instances":[{"id":"structure","vertices_xyz":[[-3.,-3.,0.],[3.,-3.,0.],[0.,3.,0.]],"triangles":[[0,1,2]]}]
    })).unwrap(), Default::default()).unwrap();
    d.state.collisions.synthetic_structure_mesh(
        3,
        crate::dynamic_collision::Pose::at([100., 3., z]),
        mesh,
        Some(9),
    );
}

#[test]
fn closed_gate_blocks_placement_until_removed() {
    let mut e = world(None);
    gate(&mut e, 99.5);
    fire(&mut e, 4, 100., 1000);
    assert!(logs(&e).contains("mine_placement_obstructed"));
    e.domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .collisions
        .synthetic_remove_structure(3);
    e.active.as_mut().unwrap().pending_shared.clear();
    fire(&mut e, 4, 100., 1100);
    assert_eq!(state(&e).live.len(), 1);
}

#[test]
fn closed_gate_blocks_proximity_until_removed() {
    let mut e = planted(4, None);
    gate(&mut e, 101.);
    place_victim(&mut e, [100., 3., 102.]);
    e.tick_deployables(ms(1300), 1).unwrap();
    assert!(!logs(&e).contains("deployable_trigger"));
    e.domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .collisions
        .synthetic_remove_structure(3);
    place_victim(&mut e, [100., 3., 101.5]);
    e.tick_deployables(ms(1600), 1).unwrap();
    assert!(logs(&e).contains("deployable_trigger"));
}

#[test]
#[ignore = "release timing on a synthetic full roster"]
fn measure_full_world_mines() {
    use crate::domination_structural_world::acquisition_frag_ground_damage::domination_tests;
    use std::time::Instant;
    let trials = if cfg!(debug_assertions) { 2 } else { 31 };
    for blasts in [0, 1, 10] {
        let mut timings = Vec::new();
        for _ in 0..trials {
            let roster = crate::world_capacity_tests::full_domination_roster();
            let mut e = domination_tests::fixture(0, 1, true);
            e.active = roster.active;
            e.peers = roster.peers;
            e.bot_registry = roster.bot_registry;
            e.match_started = true;
            let mut base = world(None);
            e.item_catalog = base.item_catalog;
            e.character_damage_rules = base.character_damage_rules;
            e.v212 = base.v212;
            let equipped = base.active.take().unwrap();
            let team = e.active.as_ref().unwrap().team();
            let mut enemies = Vec::new();
            for a in e.active.iter_mut().chain(e.peers.values_mut()) {
                crate::spawn_progression::ready(a);
                a.ground_vehicle_batch = e.ground_vehicles.as_ref().unwrap().batch_count();
                a.current_inventory_handle = equipped.current_inventory_handle;
                a.spawned_loadout = equipped.spawned_loadout.clone();
                let mut feet = [150., 3., 150.];
                if a.team() != team && enemies.len() < 10 {
                    feet = [100. + 20. * enemies.len() as f32, 3., 102.];
                    enemies.push(a.reservation.id.clone());
                }
                place(a, feet);
            }
            assert_eq!(enemies.len(), 10);
            assert_eq!(e.bot_combat_snapshots().len(), 224);
            if blasts == 0 {
                gate(&mut e, 101.);
            }
            e.domination_gameplay.as_mut().unwrap().state.filter_rows[6] |= 1 << 21;
            seed(&mut e, Kind::Personnel, [100., 3.08, 100.]);
            let s = e.deployables.as_mut().unwrap();
            let mine = s.live[&0].clone();
            for i in 0..CAP {
                let mut m = mine.clone();
                m.source.projectile_id |= u32::from(i);
                m.serial = u64::from(i) + 1;
                if blasts > 0 {
                    m.origin[0] += 20. * f32::from(i % 16);
                    m.origin[2] += 20. * f32::from(i / 16);
                }
                s.live.insert(i, m);
            }
            // Finish initial replication before measuring the armed sample.
            for _ in 0..32 {
                e.tick_deployables(ms(1000), 1).unwrap();
                for a in e.active.iter_mut().chain(e.peers.values_mut()) {
                    a.pending_shared.clear();
                }
            }
            assert!(state(&e).pending.is_empty());
            if blasts == 0 {
                place(e.peers.get_mut(&enemies[0]).unwrap(), [100., 3., 101.5]);
            } else {
                for m in e
                    .deployables
                    .as_mut()
                    .unwrap()
                    .live
                    .values_mut()
                    .take(blasts)
                {
                    m.fired = true;
                }
            }
            e.writer.clear();
            let start = Instant::now();
            let messages = e.tick_mines(ms(1300), 1, 10).unwrap();
            timings.push(start.elapsed().as_micros());
            std::hint::black_box(messages);
            assert_eq!(
                logs(&e).matches("deployable_blast").count(),
                blasts,
                "{}",
                logs(&e)
            );
            assert_eq!(
                enemies
                    .iter()
                    .filter(|id| e.peers[*id].last_damage.health_quarter_points < 400)
                    .count(),
                blasts
            );
            if blasts == 0 {
                assert_eq!(state(&e).scan_start, 32);
            }
        }
        timings.sort_unstable();
        eprintln!(
            "blasts={blasts} samples={trials} median={}us p95={}us",
            timings[trials / 2],
            timings[trials * 95 / 100]
        );
    }
}

fn placement_rows(e: &World) -> Vec<Value> {
    e.writer
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|row| row["op"] == "deployable" && row["action"] == "place")
        .collect()
}

#[test]
fn stationary_mines_use_server_index_without_a_predicted_flight() {
    use crate::weapon_scavenge::tests::request;
    for (gear, slot) in [(4, 2), (5, 0)] {
        let mut e = world(None);
        let bytes = indexed_wire(1, 261, slot, gear, 100., e.wire_profile);
        let ack = e.handle(request(1, &bytes), ms(1000), 1);
        assert!(ack.ok, "{:?}", ack.error);
        let rows = placement_rows(&e);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert!(row["denial"].is_null(), "{row}");
        assert_eq!(row["result"]["index"], 0);
        assert_eq!(row["request"]["shooter_client_index"], 261);
        assert_eq!(row["request"]["projectile_index"], slot);
        assert_eq!(state(&e).live[&0].source.player, 1);
        assert_eq!(state(&e).spent.values().copied().collect::<Vec<_>>(), [1]);
        assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
        assert!(!row.to_string().contains("reservation"));
    }
}

fn attempt(e: &mut World, shooter: u16, client: u16, slot: u16, gear: u8, t: u64) {
    let mut bytes = indexed_wire(shooter, client, slot, gear, 100., e.wire_profile);
    bytes[1] = 0x10;
    dispatch(e, &bytes, t).unwrap();
}

#[test]
fn placement_denials_identify_bad_fields_and_never_spend_or_remove() {
    for (shooter, client, slot, gear, reason) in [
        (1, 261, 0, 5, "mine_missing_initial_objects"),
        (0, 261, 0, 4, "mine_shooter_id_mismatch"),
        (1, 0, 0, 4, "mine_shooter_client_index_mismatch"),
        (1, 262, 0, 5, "mine_shooter_client_index_mismatch"),
        (1, 261, 0, 7, "mine_shooter_client_index_mismatch"),
        (1, 261, 4, 5, "mine_projectile_index_out_of_range"),
        (1, 1, 256, 4, "mine_projectile_index_out_of_range"),
    ] {
        let mut e = world(None);
        if reason == "mine_missing_initial_objects" {
            e.active.as_mut().unwrap().initial_objects = None;
        }
        attempt(&mut e, shooter, client, slot, gear, 1000);
        let row = &placement_rows(&e)[0];
        assert_eq!(row["denial"], reason, "{row}");
        assert_eq!(row["player"], 1);
        let req = &row["request"];
        assert_eq!(req["target"], u32::MAX);
        assert_eq!(req["shooter_id"], 0x0380_0000 | u32::from(shooter));
        assert_eq!(req["shooter_client_index"], client);
        assert_eq!(req["projectile_index"], slot);
        assert_eq!(req["holder"], "none");
        assert!(state(&e).spent.is_empty() && state(&e).live.is_empty());
        assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
    }
}

#[test]
fn stationary_denial_is_bounded_and_leaves_stock_for_retry() {
    let mut e = world(None);
    let mut bytes = indexed_wire(1, 261, 0, 5, 150., e.wire_profile);
    bytes[1] = 0x10;
    for t in 1000..1100 {
        dispatch(&mut e, &bytes, t).unwrap();
    }
    let rows = placement_rows(&e);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["denial"], "mine_out_of_reach");
    assert!(state(&e).spent.is_empty());
    assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
    attempt(&mut e, 1, 261, 0, 5, 1100);
    attempt(&mut e, 1, 261, 0, 5, 2000);
    let rows = placement_rows(&e);
    assert_eq!(rows.len(), 3);
    assert!(rows[1]["denial"].is_null());
    assert_eq!(rows[2]["denial"], "mine_refire");
    assert_eq!(state(&e).spent.values().next(), Some(&1));
    assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
}

#[test]
fn owner_slot_denials_preserve_each_holder() {
    use crate::{
        hospital_rocket_runtime::tests as hospital, infantry_rocket_runtime::tests as infantry,
    };
    for (holder, reason) in [
        ("flight", "mine_projectile_flight_active"),
        ("replica", "mine_projectile_replica_held"),
        ("hospital_rocket", "mine_hospital_rocket_active"),
        ("infantry_rocket", "mine_infantry_rocket_active"),
        ("cleanup", "mine_projectile_cleanup_pending"),
    ] {
        let mut e = world(None);
        match holder {
            "flight" | "replica" => {
                e.active
                    .as_mut()
                    .unwrap()
                    .spawned_loadout
                    .as_mut()
                    .unwrap()
                    .inventories[0]
                    .slots[4] = Some(4);
                fire(&mut e, 4, 100., 1000);
                let a = e.active.as_mut().unwrap();
                assert!(a.projectiles.get(0).is_some());
                assert!(a.projectile_replicas.holds(0));
                if holder == "replica" {
                    a.projectiles = Default::default();
                }
            }
            "hospital_rocket" => {
                let mut h = hospital::tick_fixture();
                let bytes = hospital::launch_wire(&h, 0, 1);
                dispatch(&mut h, &bytes, 1000).unwrap();
                e.active.as_mut().unwrap().hospital_rocket_flights =
                    h.active.unwrap().hospital_rocket_flights;
            }
            "infantry_rocket" => {
                let mut i = infantry::fixture();
                infantry::launch(&mut i, 0, 511, 1000);
                e.active.as_mut().unwrap().infantry_rocket_state =
                    i.active.unwrap().infantry_rocket_state;
            }
            _ => fire(&mut e, 5, 150., 1000),
        }
        let before = e.active.as_ref().unwrap().pending_shared.clone();
        attempt(&mut e, 1, 1, 0, 5, 2000);
        let rows = placement_rows(&e);
        let row = rows.last().unwrap();
        assert_eq!(row["denial"], reason, "{row}");
        assert_eq!(row["request"]["holder"], holder);
        assert!(state(&e).spent.is_empty());
        // The server-owned form shares only the numeric index with this object.
        attempt(&mut e, 1, 261, 0, 5, 2100);
        assert_eq!(state(&e).live.len(), 1);
        assert_eq!(e.active.as_ref().unwrap().pending_shared, before);
        assert_eq!(
            placement_rows(&e).last().unwrap()["request"]["holder"],
            holder
        );
    }
}

#[test]
fn server_index_does_not_authorize_frags_or_launchers() {
    let mut frag = world(None);
    frag.active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[0]
        .slots[4] = Some(4);
    let mut launcher = crate::infantry_rocket_runtime::tests::fixture();
    launcher.v212 = frag.v212;
    launcher.enable_deployables(Catalog::default());
    for (e, gear) in [
        (&mut frag, 4),
        (&mut launcher, crate::infantry_rockets::GEAR_SLOT),
    ] {
        let player = e.active.as_ref().unwrap().reservation.player;
        attempt(e, player, 261, 0, gear, 1000);
        assert!(
            logs(e).contains("unowned_projectile_shooter"),
            "{}",
            logs(e)
        );
        assert!(placement_rows(e).is_empty());
        let a = e.active.as_ref().unwrap();
        assert!(!a.infantry_rocket_state.occupies(0));
        assert!(a.projectiles.get(0).is_none());
        assert!(!e.projectile_cleanup_pending(a, 0));
    }
}

#[test]
fn server_index_requires_untargeted_1793_mine() {
    let mut e = world(None);
    let mut bytes = indexed_wire(1, 261, 0, 5, 100., e.wire_profile);
    bytes[1] = 0x10;
    bytes[45] = 0; // Inside the 32-bit target after the 10-bit power.
    dispatch(&mut e, &bytes, 1000).unwrap();
    assert_eq!(placement_rows(&e)[0]["denial"], "mine_unexpected_target");
    assert!(state(&e).spent.is_empty());
    for enabled in [true, false] {
        let mut e = world(None);
        if enabled {
            e.v212 = None;
        } else {
            e.deployables = None;
        }
        attempt(&mut e, 1, 261, 0, 5, 1000);
        assert!(placement_rows(&e).is_empty());
        assert!(logs(&e).contains("unowned_projectile_shooter"));
    }
}

#[test]
fn stationary_placement_reports_each_live_player_gate() {
    for reason in [
        "mine_match_not_started",
        "mine_round_inactive",
        "mine_player_not_entered",
        "mine_player_not_ready",
        "mine_player_not_alive",
        "mine_player_mounted",
    ] {
        let mut e = world(None);
        let a = e.active.as_mut().unwrap();
        match reason {
            "mine_match_not_started" => e.match_started = false,
            "mine_round_inactive" => {
                e.round.outcome = Some(crate::match_flow::Outcome {
                    winner: 0,
                    major: false,
                    deadline: ms(500),
                    finalized: true,
                })
            }
            "mine_player_not_entered" => a.entered_game = false,
            "mine_player_not_ready" => a.ready_for_updates = false,
            "mine_player_not_alive" => a.life = CharacterLife::AwaitingRespawn { generation: 4 },
            "mine_player_mounted" => a.mounted_seat = Some(0),
            _ => unreachable!(),
        }
        attempt(&mut e, 1, 261, 0, 4, 1000);
        assert_eq!(placement_rows(&e)[0]["denial"], reason);
        assert!(state(&e).spent.is_empty());
        assert!(e.active.as_ref().unwrap().pending_shared.is_empty());
    }
}

#[path = "resistance_tests.rs"]
mod resistance;

#[path = "crawl_tests.rs"]
mod crawl;
