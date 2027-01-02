//! Synthetic legacy bunker event regressions; no game assets or captures.
use super::*;
use crate::spawn_progression::{engine, ready, reserve};
use std::sync::Arc;

fn synthetic_structure_catalog() -> Value {
    json!({
        "schema_version":1,"application_id":20230,
        "native_rules":{"health_condition_threshold_percent":[70.,40.,15.],
            "dead_below_health":1.,"minimum_rebuilt_health_percent":15.},
        "resources":{
            "settings/mag_game_settings.lua":{"MAGGameRules":{"FriendlyFireDamageMultiplier":0.25}},
            "settings/gameproperties.zpr":{"GameCreationPropertiesTable":{"m_gameCreationTypes":{
                "synthetic":{"GameCreationType":{"m_gameRules":{"FriendlyFireDamageMultiplier":0.25}}}}}},
            "vehicle_damagemodel.lua":{"ArmorTypeInfoList":{"ArmorTypes":{
                "ArmorTypeInfo0":{"ArmorTypeInfo":{"rating":6.,"prevention":0.5,"m_coverage":[1.,1.,1.,1.]}}}}},
            "vehicle_collision_info.lua":{"VehicleCollisionData":{"CollisionBodyMapping":
                (0..16).map(|i|(format!("CollisionBodyInfo{i}"),json!({"CollisionBodyInfo":{
                    "armorArea":0,"hitpointArea":0,"hitpointMult":1.}}))).collect::<serde_json::Map<_,_>>()}}
        },
        "repair":{"item_id":99,"parameters":{"activeitem_type":"kActiveItemRepairkit","cooldown_time":1.},
            "globals":{"repairkit_repair_amount":10.,"repairkit_repair_distance":3.,"repairkit_repair_radius":1.},
            "skill_modifiers":{}},
        "profiles":(0..3).map(|faction|json!({"vehicle_type":"DefensiveEmplacement","faction":faction,
            "model":"synthetic","properties_source":format!("synthetic-{faction}"),
            "damage_properties":{"MaxHitpoints":200.,"ArmorType":1,"DamageCriticalHealthLossRate":0.,
                "CanBeRepairedFromDestroyed":true,"RepairedHealthPct":50.,"TimeToRepairInSeconds":-1.}
        })).collect::<Vec<_>>()
    })
}

fn catalog() -> StructureCatalog {
    StructureCatalog::from_value(synthetic_structure_catalog()).unwrap()
}

pub(crate) fn fixture(actor_team: u8, bunker_team: u8, same_faction: bool) -> Engine<Vec<u8>> {
    let mut engine = engine();
    reserve(&mut engine, 0);
    engine.wire_profile = engine.wire_profiles.profile(20230).unwrap();
    engine.item_catalog = item_catalog::bunker_test_items::catalog();
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.wire_profile = engine.wire_profile;
    actor.squad_catalog = Arc::new(
        actor
            .squad_catalog
            .for_squad(u16::from(actor_team) * 16)
            .unwrap(),
    );
    actor.reservation.character.faction = if same_faction { 0 } else { 2 };
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    let handle = replication::InventoryHandle {
        update_id: 1,
        inventory_index: 0,
    };
    let equipped = replication::InventoryItem {
        inventory_update_id: 1,
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count: 7,
        reloading: false,
    };
    let mut slots = [None; 22];
    slots[0] = Some(13);
    slots[3] = Some(99);
    actor.spawned_loadout = Some(replication::CharacterLoadout {
        inventories: std::array::from_fn(|_| replication::CharacterInventory {
            update_id: 1,
            slots,
        }),
        handle,
        primary: equipped,
        primary_equipped: true,
        single: None,
    });
    actor.current_inventory_handle = Some(handle);
    actor.observed_primary = Some(equipped);
    actor.primary_equipped = true;
    let catalog = catalog();
    let profile = catalog.profile(0).unwrap().clone();
    let health = BunkerHealth::for_profile(&profile, &catalog).unwrap();
    engine.bunker_world = Some(BunkerWorld {
        catalog,
        bunkers: BTreeMap::from([(
            0,
            Bunker {
                assist_generation: 0,
                id: "synthetic-bunker".into(),
                spawn: 0,
                faction: 0,
                team: bunker_team,
                last_health_update: Duration::ZERO,
                repair_points: vec![],
                profile,
                health,
                damage: VehicleDamage {
                    last_location_and_type: 0,
                    health_quarter_points: 800,
                    conditions: 0,
                    last_attacker: u32::MAX,
                    last_source_object: u32::MAX,
                    last_user_data: 0,
                },
                exit: None,
                hospital: None,
                vehicle_state: VehicleState::Operational,
                turret_destruction_started: false,
                turret_wrecked: false,
            },
        )]),
        vehicle_token: 1,
        hospital_spawn_sha256: None,
        hospital_structure_sha256: None,
        hospital_turrets: Default::default(),
        pending_placements: 0,
        wreck_wire: Default::default(),
        commands: BTreeMap::new(),
        server_numbered_hospitals: false,
    });
    engine
}
fn health(engine: &Engine<Vec<u8>>) -> f32 {
    engine.bunker_world.as_ref().unwrap().bunkers[&0]
        .health
        .hp()
}
fn repair(engine: &mut Engine<Vec<u8>>) -> Vec<OutboundMessage> {
    engine
        .structure_event(
            &Ok(protocol::GameMessage::Repair(protocol::Repair {
                target_object_id: 0x0d80_0000,
            })),
            Duration::from_secs(1),
            1,
        )
        .unwrap()
        .unwrap()
}
fn equip_repair(engine: &mut Engine<Vec<u8>>) {
    let actor = engine.active.as_mut().unwrap();
    actor.observed_primary.as_mut().unwrap().gear_slot = 3;
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .get_mut(&0)
        .unwrap()
        .health
        .damage(40.)
        .unwrap();
}
fn bullet(engine: &mut Engine<Vec<u8>>, penetration_milli: u16) -> Vec<OutboundMessage> {
    engine
        .structure_event(
            &Ok(protocol::GameMessage::Hit(bullet_hit::NetMessageHit {
                gear_index: 0,
                fire_mode: 0,
                hit_location: 0,
                client_data: 0,
                defender: 0x0d80_0000,
                hit_origin: [0.; 3],
                hit_dest: [1.; 3],
                penetration_milli,
            })),
            Duration::from_secs(1),
            1,
        )
        .unwrap()
        .unwrap()
}

#[test]
fn repair_rejects_same_faction_on_opposing_actual_teams() {
    for (actor_team, bunker_team) in [(0, 1), (1, 0)] {
        let mut engine = fixture(actor_team, bunker_team, true);
        equip_repair(&mut engine);
        assert!(repair(&mut engine).is_empty());
        assert_eq!(health(&engine), 160.);
        assert!(
            std::str::from_utf8(&engine.writer)
                .unwrap()
                .contains("repair_requires_allied_onfoot_actor")
        );
    }
}
#[test]
fn repair_admits_different_factions_on_the_same_actual_team() {
    for team in [0, 1] {
        let mut engine = fixture(team, team, false);
        equip_repair(&mut engine);
        assert_eq!(repair(&mut engine).len(), 1);
        assert_eq!(health(&engine), 170.);
        assert_eq!(
            engine.next_repair["synthetic-reservation-0000"],
            Duration::from_secs(2)
        );
    }
}
#[test]
fn bullets_scale_allied_damage_on_either_actual_team_before_vehicle_armor() {
    for team in [0, 1] {
        for same_faction in [false, true] {
            let mut engine = fixture(team, team, same_faction);
            assert_eq!(bullet(&mut engine, 500).len(), 1);
            // 80 * .5 penetration * .25 friendly scale, then (10 - 6) * .5 armor = 2.
            assert_eq!(health(&engine), 198.);
        }
    }
}
#[test]
fn bullets_do_full_raw_damage_to_opposing_actual_teams_in_both_directions() {
    for (actor_team, bunker_team) in [(0, 1), (1, 0)] {
        for same_faction in [false, true] {
            let mut engine = fixture(actor_team, bunker_team, same_faction);
            assert_eq!(bullet(&mut engine, 500).len(), 1);
            // Full raw 80 * .5 penetration, then (40 - 6) * .5 armor = 17.
            assert_eq!(health(&engine), 183.);
        }
    }
}
#[test]
fn pending_already_resolved_damage_is_not_scaled_or_armored_again() {
    for team in [0, 1] {
        let mut engine = fixture(team, team, true);
        engine
            .pending_bunker_damage
            .push_back((0, 17., "synthetic-resolved".into()));
        let update = replication::ObjectUpdate {
            header: UpdateHeader {
                sequence: 1,
                nak_sequence: 0,
                client_index: 0,
                object_type_mask: 0,
                timestamp_ms: 1,
            },
            wire: &[],
        };
        assert_eq!(
            engine
                .structure_event(
                    &Ok(protocol::GameMessage::ObjectUpdate(update)),
                    Duration::from_secs(1),
                    1
                )
                .unwrap()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(health(&engine), 183.);
        assert!(engine.pending_bunker_damage.is_empty());
    }
}
#[test]
fn allied_repair_still_requires_onfoot_equipment_ready_life_and_cooldown() {
    for guard in [
        "mounted", "unready", "dead", "tool", "cooldown", "healthy", "critical", "rebuild",
    ] {
        let mut engine = fixture(0, 0, true);
        equip_repair(&mut engine);
        match guard {
            "mounted" => engine.active.as_mut().unwrap().mounted_seat = Some(0),
            "unready" => engine.active.as_mut().unwrap().ready_for_updates = false,
            "dead" => {
                engine.active.as_mut().unwrap().life =
                    CharacterLife::AwaitingRespawn { generation: 1 }
            }
            "tool" => {
                engine
                    .active
                    .as_mut()
                    .unwrap()
                    .observed_primary
                    .as_mut()
                    .unwrap()
                    .gear_slot = 0
            }
            "cooldown" => {
                engine
                    .next_repair
                    .insert("synthetic-reservation-0000".into(), Duration::from_secs(2));
            }
            "healthy" => engine
                .bunker_world
                .as_mut()
                .unwrap()
                .bunkers
                .get_mut(&0)
                .unwrap()
                .health
                .repair(40.)
                .unwrap(),
            "critical" => engine
                .bunker_world
                .as_mut()
                .unwrap()
                .bunkers
                .get_mut(&0)
                .unwrap()
                .health
                .damage(140.)
                .unwrap(),
            "rebuild" => {
                let b = engine
                    .bunker_world
                    .as_mut()
                    .unwrap()
                    .bunkers
                    .get_mut(&0)
                    .unwrap();
                b.health.damage(200.).unwrap();
                b.profile.can_repair_destroyed = false;
            }
            _ => unreachable!(),
        }
        let before = health(&engine);
        assert!(repair(&mut engine).is_empty(), "{guard}");
        assert_eq!(health(&engine), before, "{guard}");
    }
}

#[test]
fn retail_profile_does_not_gain_legacy_repair_authority() {
    let mut engine = fixture(0, 0, true);
    equip_repair(&mut engine);
    engine.wire_profile = engine.wire_profiles.profile(20231).unwrap();
    engine.active.as_mut().unwrap().wire_profile = engine.wire_profile;
    assert!(repair(&mut engine).is_empty());
    assert_eq!(health(&engine), 160.);
    assert!(
        std::str::from_utf8(&engine.writer)
            .unwrap()
            .contains("repair_inventory_unavailable")
    );
}

#[test]
fn bunker_hits_preserve_weapon_mount_and_life_admission() {
    for guard in ["wrong_gear", "passenger", "unready", "dead", "critical"] {
        let mut engine = fixture(0, 0, true);
        match guard {
            "wrong_gear" => {
                engine
                    .active
                    .as_mut()
                    .unwrap()
                    .observed_primary
                    .as_mut()
                    .unwrap()
                    .gear_slot = 1
            }
            "passenger" => engine.active.as_mut().unwrap().mounted_seat = Some(1),
            "unready" => engine.active.as_mut().unwrap().ready_for_updates = false,
            "dead" => {
                engine.active.as_mut().unwrap().life =
                    CharacterLife::AwaitingRespawn { generation: 1 }
            }
            "critical" => engine
                .bunker_world
                .as_mut()
                .unwrap()
                .bunkers
                .get_mut(&0)
                .unwrap()
                .health
                .damage(180.)
                .unwrap(),
            _ => unreachable!(),
        }
        let before = health(&engine);
        assert!(bullet(&mut engine, 1000).is_empty(), "{guard}");
        assert_eq!(health(&engine), before, "{guard}");
    }
}

/// 2.12: the engineer repair tool restores a critical or wrecked turret
/// (health 0) per the hospital's data; once rebuilt, the hospital goes back to
/// Operational with its gunner seat open.
#[test]
fn v212_repair_restores_a_wrecked_turret() {
    let mut engine = fixture(0, 0, true);
    equip_repair(&mut engine);
    engine.runtime_application_id = Some(20231);
    engine.wire_profile = engine.wire_profiles.profile(20231).unwrap();
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default(),
    ));
    assert!(engine.hospital_turret_wreck(), "on by default for 2.12");
    let actor = engine.active.as_mut().unwrap();
    actor.wire_profile = engine.wire_profile;
    actor.emplacement_creation = Some(Vec::new());
    let retail = crate::resources::tests::retail_items();
    let mut raw = retail.raw().clone();
    raw["items"]["FactionItemList0:2"]["name"] = json!("repairkit");
    raw["items"]["FactionItemList0:2"]["definition"]["name"] = json!("repairkit");
    raw["definitions"]["active_items"] = json!({"repairkit":{"parameters":{}}});
    engine.item_catalog = Arc::new(
        item_catalog::ItemCatalog::from_value_for_application(
            raw,
            retail.character_blast_rules(),
            20231,
        )
        .unwrap(),
    );
    let world = engine.bunker_world.as_mut().unwrap();
    world.hospital_spawn_sha256 = Some("qualified synthetic profile".into());
    world.catalog = StructureCatalog::from_value({
        let mut raw = synthetic_structure_catalog();
        raw["repair"]["item_id"] = json!(2);
        raw
    })
    .unwrap();
    let bunker = world.bunkers.get_mut(&0).unwrap();
    bunker.hospital = Some(HospitalAccess {
        mount_radii: vec![],
        max_occupancy: 12,
        passenger_seats: 12,
        direct_damage: true,
    });
    bunker.profile.can_repair_destroyed = true;
    bunker.health.rebuild_percent = 100.0;
    world
        .hospital_turrets
        .insert(0, crate::hospital_turrets::Runtime::new(4, Some(5)));
    let bunker = world.bunkers.get_mut(&0).unwrap();
    // Wrecked by damage: health 0, the hospital still in action.
    bunker.health.damage(1000.0).unwrap();
    bunker.turret_wrecked = true;
    let max = bunker.health.max;
    engine
        .active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[0]
        .slots[3] = Some(2);

    // A repair from 0 is accepted (no critical or destroyed refusal).
    assert!(!repair(&mut engine).is_empty());
    assert!(health(&engine) > 0.0);
    assert!(engine.bunker_world.as_ref().unwrap().bunkers[&0].turret_wrecked);
    // The use that reaches full health rebuilds the turret.
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .bunkers
        .get_mut(&0)
        .unwrap()
        .health
        .set(max - 0.5);
    assert!(!repair(&mut engine).is_empty());
    let world = engine.bunker_world.as_ref().unwrap();
    assert!(!world.bunkers[&0].turret_wrecked);
    // The restore puts the hospital back to Operational with the turret's
    // full inventory (its weapons were emptied while wrecked).
    let restore = HospitalUpdate {
        object_index: 0,
        state: Some(VehicleState::Operational),
        damage: Some(world.bunkers[&0].damage),
        kills_occupants: false,
        kills_gunner: false,
        turret_inventory: Some(world.hospital_turrets[&0].definition(false)),
        turret_active: None,
        overheat: None,
        destroys_turret: false,
        restores_turret: false,
    }
    .encode(1, 1000, engine.wire_profile)
    .unwrap()
    .unwrap();
    assert_eq!(
        engine.active.as_ref().unwrap().pending_shared.back(),
        Some(&restore)
    );
    assert_eq!(
        world.bunkers[&0].wire_state(WreckWire::Destroyed),
        VehicleState::Operational
    );
    assert!(!world.bunkers[&0].health.destroyed);
    let log = String::from_utf8_lossy(&engine.writer).to_string();
    assert!(
        !log.contains("critical_bunker_repair_requires_destruction"),
        "{log}"
    );
}

#[test]
fn retail_hospital_repair_requires_bound_wire_tool_and_fans_out() {
    let mut engine = fixture(0, 0, true);
    equip_repair(&mut engine);
    engine.runtime_application_id = Some(20231);
    engine.wire_profile = engine.wire_profiles.profile(20231).unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.wire_profile = engine.wire_profile;
    actor.emplacement_creation = Some(Vec::new());
    let world = engine.bunker_world.as_mut().unwrap();
    world.hospital_spawn_sha256 = Some("qualified synthetic profile".into());
    world.bunkers.get_mut(&0).unwrap().hospital = Some(HospitalAccess {
        mount_radii: vec![],
        max_occupancy: 12,
        passenger_seats: 12,
        direct_damage: true,
    });

    let retail = crate::resources::tests::retail_items();
    engine.item_catalog = retail.clone();
    assert!(repair(&mut engine).is_empty());
    assert_eq!(health(&engine), 160.);
    let mut raw = retail.raw().clone();
    raw["items"]["FactionItemList0:2"]["name"] = json!("repairkit");
    raw["items"]["FactionItemList0:2"]["definition"]["name"] = json!("repairkit");
    raw["definitions"]["active_items"] = json!({"repairkit":{"parameters":{}}});
    engine.item_catalog = Arc::new(
        item_catalog::ItemCatalog::from_value_for_application(
            raw,
            retail.character_blast_rules(),
            20231,
        )
        .unwrap(),
    );
    let world = engine.bunker_world.as_mut().unwrap();
    world.catalog = StructureCatalog::from_value({
        let mut raw = synthetic_structure_catalog();
        raw["repair"]["item_id"] = json!(2);
        raw
    })
    .unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[3] = Some(2);
    let mut other = fixture(0, 0, true).active.take().unwrap();
    other.reservation.player = 1;
    other.reservation.id = "other".into();
    other.emplacement_creation = Some(Vec::new());
    other.wire_profile = engine.wire_profile;
    engine.peers.insert(other.reservation.id.clone(), other);

    let messages = repair(&mut engine);
    assert_eq!(messages.len(), 2);
    assert!(
        messages
            .iter()
            .all(|m| protocol::decode_hex(&m.payload_hex) == [2, 4, 0, 0, 1, 35, 1])
    );
    assert_eq!(
        engine.active.as_ref().unwrap().reward_statistics.get(&35),
        Some(&1)
    );
    assert_eq!(health(&engine), 170.);
    let reporter = engine
        .active
        .as_ref()
        .unwrap()
        .pending_shared
        .back()
        .unwrap();
    assert_eq!(engine.peers["other"].pending_shared.back(), Some(reporter));
}

#[test]
fn v212_assist_bunker_bullet_hits_turret() {
    let mut engine = fixture(1, 0, false);
    engine.enable_test_vehicle_assists();
    assert_eq!(bullet(&mut engine, 500).len(), 1);
    assert_eq!(health(&engine), 183.);
    engine.assert_active_contributed(0x0d80_0000);
}

#[test]
fn v212_assist_indexed_hospital_bullet_hits_turret() {
    let mut engine = crate::hospital_rocket_runtime::tests::tick_fixture();
    engine.enable_test_vehicle_assists();
    super::domination_bunker_seat_tests::only_hospital(&mut engine, 5, (0, 0));
    engine.item_catalog = human_kill_reward_tests::combat_items_for_ground_test(50.);
    let armed = human_kill_reward_tests::fixture().active.take().unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.mounted_bunker = None;
    actor.mounted_seat = None;
    actor.spawned_loadout = armed.spawned_loadout;
    actor.current_inventory_handle = armed.current_inventory_handle;
    actor.observed_primary = armed.observed_primary;
    actor.primary_equipped = true;
    let hp = |e: &Engine<Vec<u8>>| e.bunker_world.as_ref().unwrap().bunkers[&5].health.hp();
    let before = hp(&engine);
    engine
        .structure_event(
            &Ok(protocol::GameMessage::Hit(bullet_hit::NetMessageHit {
                gear_index: 0,
                fire_mode: 0,
                hit_location: 0,
                client_data: 0,
                defender: 0x0d80_0005,
                hit_origin: [0.; 3],
                hit_dest: [1.; 3],
                penetration_milli: 1000,
            })),
            Duration::from_secs(1),
            1,
        )
        .unwrap()
        .unwrap();
    assert!(
        hp(&engine) < before,
        "{}",
        String::from_utf8_lossy(&engine.writer)
    );
    engine.assert_active_contributed(0x0d80_0005);
}
