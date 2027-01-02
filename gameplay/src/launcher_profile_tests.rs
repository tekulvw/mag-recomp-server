//! Synthetic profile manifests and launcher rules. Only build identifiers,
//! equipment IDs and the constraints checked by the readers are pinned.
use super::*;
use crate::{retail_build::V212, underbarrel_launchers::tests as rifles};
use std::sync::Arc;

fn launcher_items(files: &World) -> Arc<crate::item_catalog::ItemCatalog> {
    let (mut items, mut combat, pairs) = rifles::rifle_documents();
    items["build"]["source_archive_sha256"] = json!(V212.game_archive);
    let mut guided = Vec::new();
    for (faction, (id, name)) in [
        (1089, "rocket_green"),
        (2111, "rocket_black"),
        (3137, "rocket_red"),
    ]
    .into_iter()
    .enumerate()
    {
        let list = format!("FactionItemList{}", faction + 1);
        let launcher = format!("guided_{id}");
        let sight = format!("sight_{id}");
        let ordinal = id - (faction + 1) * 1024 - 50;
        for (slot, item, kind, group) in [
            (ordinal, &launcher, "kWeapon", "weapons"),
            (ordinal + 2, &sight, "kAttachmentItem", "attachments"),
        ] {
            let key = format!("{list}:{slot}");
            items["items"][&key] = json!({"authored_ref":key,"faction_list":list,
                "local_ordinal":slot,"wire_item_id":null,"name":item,"item_type":kind,
                "definition":{"group":group,"name":item}});
        }
        items["definitions"]["attachments"][&sight] = json!({"parameters":{"id":sight}});
        items["definitions"]["weapons"][&launcher] = json!({"parameters":{
            "id":launcher,"ammo_name":name,"category":"kWepCategoryRocketLauncher",
            "fire_param_id":"kFireParamSecondary","initial_fire_mode":"kSemiAuto",
            "infinite_ammo":false,"bSupportLightAmmoPack":false,"use_turret_mesh":false,
            "alternate_firepoint":"","required_sight_attachment":sight,
            "attachment_list":{"WeaponAttachment0":{"WeaponAttachment":{"name":sight}}},
            "magazine_capacity":1,"initial_magazine_count":3,
            "fire_mode":{"refire_time":0.9,"reload_time":4.3,
                "fire_modes":{"FireModeTypeClass0":{"FireModeTypeClass":{"fire_mode_value":"kSemiAuto"}}}}
        }});
        let mut ammo = crate::guided_launchers::tests::ammo(200., 1300.);
        ammo["id"] = json!(name);
        let token = crate::hospital_rockets::ammo_crc32(name).unwrap();
        items["definitions"]["projectile_ammo"][name] =
            json!({"native_token_u32":token,"parameters":ammo});
        guided.push(json!({"faction":faction,"item_id":id,"stock_sight_item_id":id+2,"ammo_token":token,
            "weapon":{"magazine_size":1,"initial_magazine_count":3,"refire_seconds":0.9,"reload_seconds":4.3},
            "flight":{"radius_m":0.05,"capsule_spine_local_xyz":[0,0,0.05],"speed_mps":60,
                "armed_time_seconds":0.1,"auto_explode_distance_m":150,"lifetime_seconds":10,"age_grace_seconds":2},
            "blast":{"half_radius_m":2,"outer_radius_m":5,"material_penetration":1.7,"character_hp":200,"vehicle_hp":1300},
            "steering":{"guided_decision_min_seconds":0.01,"guided_decision_max_seconds":0.1,
                "guided_max_direction_change":0.07,"dumb_decision_min_seconds":0.01,"dumb_decision_max_seconds":0.01,
                "dumb_direction_change_min":0.005,"dumb_direction_change_max":0.005,"dumb_cruise_range_m":2,"dumb_max_range_m":150}}));
    }
    let digest = crate::navmesh::sha256(&serde_json::to_vec(&items).unwrap());
    let pin = "a".repeat(64);
    combat["provenance"] = json!({"source_set":"retail-v2.12","engine_sha256":V212.engine,
        "source_archive_sha256":V212.game_archive,"catalog_sha256":digest,"armory_sha256":pin});
    let ammo = rifles::synthetic_catalog().ammo().clone();
    files.write(
        "rifle.json",
        json!({"schema":"mag_retail_underbarrel_launchers_v4",
        "application_id":20231,"attachment_slot":17,"variants":pairs,
        "ammo":{"name":ammo.name,"token":ammo.token,"authored":ammo.authored},
        "source":{"retail_elf_sha256":V212.engine,"retail_archive_sha256":V212.game_archive,
            "native_proof_sha256":pin,"input_sha256":{"items":digest,"item-bindings":pin,
            "all-factions-bootstrap-loadouts":pin,"skill-purchases":pin,"armory":pin}}}),
    );
    files.write(
        "guided.json",
        json!({"schema":"mag_retail_guided_launchers_v1",
        "application_id":20231,"acquisition":"supply_depot","variants":guided,
        "source":{"retail_elf_sha256":V212.engine,"retail_archive_sha256":V212.game_archive,
            "item_catalog_sha256":digest,"item_bindings_sha256":pin,"bootstrap_sha256":pin,
            "native_proof_sha256":pin,"skill_catalog_sha256":pin},
        "guidance":{"guided_max_range_m":150,"anchor_policy":"retail_constructor_seed",
            "anchor_y_m":{"ground":-1,"helo":-2,"hospital":1}}}),
    );
    let blast = files.write("blast.json",json!({"schema_version":1,"applications":[20230,20231],
        "character_damage":{"armor_rating_reduction":0,"armor_prevention_reduction":0,"hit_location":0,"damage_type":10}}));
    Arc::new(
        crate::item_catalog::ItemCatalog::load_for_application(
            &files.write("items.json", items),
            &blast,
            20231,
        )
        .unwrap()
        .with_retail_combat(
            crate::retail_combat::RetailCombatCatalog::from_json(&combat.to_string()).unwrap(),
        ),
    )
}

fn select_and_clear(mode: i8, map: &str) {
    let files = World::new();
    let mut engine = files.engine();
    engine.match_profiles = None;
    engine.item_catalog = launcher_items(&files);
    let [posts, _, floor] = interdiction_files(&files, map, [100, 100]);
    let (spawns, config_key, config) = match mode {
        0 => {
            let mut config = crate::spawn_progression::tests::objective_json();
            config["source"]["source_image_sha256"] = json!(V212.engine);
            (
                files.write("sab.json", crate::spawn_progression::tests::spawn_json()),
                "objective_catalog",
                config,
            )
        }
        4 => {
            let mut spawn: Value = serde_json::from_slice(
                &std::fs::read(files.dir.join("escalation-spawns.json")).unwrap(),
            )
            .unwrap();
            spawn["active"]["map_name"] = json!(map);
            spawn["maps"][0]["name"] = json!(map);
            let mut config: Value = serde_json::from_slice(
                &std::fs::read(files.dir.join("escalation-config.json")).unwrap(),
            )
            .unwrap();
            config["map_name"] = json!(map);
            let level = crate::human_static_resupply::tests::level_document(
                map,
                &"a".repeat(64),
                &"b".repeat(64),
            );
            config["source"] = json!({"level_archive":level["source"]["level_archive_sha256"],"level_clv":level["source"]["clv_sha256"]});
            (files.write("esc.json", spawn), "escalation_config", config)
        }
        5 => {
            let mut config = crate::interdiction_config::tests::synthetic();
            config["source"]["native_image"] = json!(V212.engine);
            (posts, "interdiction_config", config)
        }
        _ => unreachable!(),
    };
    let spawns_digest = crate::spawn_catalog::SpawnCatalog::load(&spawns)
        .unwrap()
        .source_sha256()
        .unwrap()
        .to_owned();
    let damage = files.write("damage.json",json!({"schema_version":1,"application_id":20231,"map_name":map,
        "game_type":mode,"friendly_fire_multiplier":0.5,"provenance":{"spawn_catalog_sha256":spawns_digest,"source":"synthetic"}}));
    let plain = json!({"profile_id":"plain","spawn_catalog":spawns,(config_key):files.write("mode.json",config),
        "collision_world":floor,"character_damage_rules":damage});
    let mut armed = plain.clone();
    armed["profile_id"] = json!("armed");
    armed["underbarrel_launchers"] = json!("rifle.json");
    armed["guided_launchers"] = json!("guided.json");
    let registry = crate::match_profiles::Registry::load(files.write(
        "launcher-profiles.json",
        json!({"format":"mag_match_profiles_v1","profiles":[armed,plain]}),
    ))
    .unwrap();
    let mut engine = engine.with_match_profiles(registry).unwrap();
    engine
        .select_match_profile("first".into(), "armed".into(), 1)
        .unwrap();
    assert!(engine.static_rocket_world().is_some());
    assert!(engine.profile_static_resupply.is_none());
    assert_eq!(
        engine
            .underbarrel_launchers
            .as_ref()
            .unwrap()
            .variants()
            .len(),
        12
    );
    assert!(
        engine
            .guided_launchers
            .as_ref()
            .unwrap()
            .variant(1, 2111)
            .is_some()
    );
    engine
        .select_match_profile("second".into(), "plain".into(), 2)
        .unwrap();
    assert!(engine.underbarrel_launchers.is_none() && engine.guided_launchers.is_none());
}

#[test]
fn sabotage_installs_and_clears_both_launchers() {
    select_and_clear(0, "synthetic_arena");
}
#[test]
fn escalation_installs_and_clears_both_launchers() {
    select_and_clear(4, "mag_3fsabotage_valor_final");
}
#[test]
fn interdiction_installs_and_clears_both_launchers() {
    select_and_clear(5, "synthetic_interdiction");
}
