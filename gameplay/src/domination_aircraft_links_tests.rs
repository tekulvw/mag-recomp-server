//! SYNTHETIC aircraft link fixtures: invented tokens, digests and indices.
use super::*;
use crate::retail_build::V1;
use serde_json::{Value, json};

const BAKU: &str = "mag_baku_final";
const LEVEL: &str = "d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8";
const CLV: &str = "be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a";

/// Points: 0 insertion; `helos` Helo points from 1; `lalos` LALO points
/// after them. Tokens are 0x100 + index.
fn catalog(source: &Value, helos: u16, lalos: u16) -> SpawnCatalog {
    let squads: Vec<_> = (0..32)
        .map(|index| {
            json!({"index":index,"team":index/16,"platoon":index%16/4,"squad":index%4,
                "faction":if index < 16 {None} else {Some(0)},"available":[0],"default_spawn":0})
        })
        .collect();
    let locations: Vec<_> = (0..=helos + lalos)
        .map(|index| {
            json!({"index":index,"token":0x100 + u32::from(index),
                "kind":if index == 0 { "insertion" } else { "unsupported" },
                "active":index == 0,"position":{"x":0.,"y":0.,"z":0.}})
        })
        .collect();
    SpawnCatalog::from_json(
        &json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":source.to_string(),
            "active":{"map_name":BAKU,"squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":2,"auto_assign_teams":true,"attacking_faction":1,
                "has_bunkers":false,"has_objectives":false},
            "maps":[{"name":BAKU,"owner_faction":0,"spawn_count":helos + lalos + 1,
                "runtime_indices_verified":true,"runtime_indices_basis":"v212_pool_census_slot",
                "squads":squads,"locations":locations}],
        })
        .to_string(),
    )
    .unwrap()
}

fn v212_source(helos: u16, lalos: u16) -> Value {
    let links: Vec<_> = (1..=helos + lalos)
        .map(|index| {
            json!({"index":index,"spawn_type":if index <= helos {4} else {5},
            "category":2,"user_class":0,"active":false,"squad_links":[]})
        })
        .collect();
    json!({"level_archive_sha256":LEVEL,"level_clv_sha256":CLV,"source_set":"retail-v2.12",
        "pool_census":{"layer_sha256":"a".repeat(64),"engine_sha256":V212.engine,
            "census_sha256":["c".repeat(64),"d".repeat(64)],"qualification":"v212_pool_census",
            "format":"mag_v212_spawn_pool_bindings","joiner":"tools/extraction/join-v212-pool-census.py"},
        "unsupported_spawn_links":links})
}

fn v212_links(helos: u16, lalos: u16) -> Value {
    let helo: Vec<_> = (1..=helos)
        .map(|index| {
            let slot = u32::from(index - 1);
            json!({"point_token":0x100 + u32::from(index),"spawn_point_index":index,
                "spawn_packed_id":format!("0x{:08x}", 39 << 24 | 0x80_0000 | u32::from(index)),
                "slot":slot,"object_id":format!("0x{:08x}", 2 << 24 | slot),
                "vehicle_type_token":0x55})
        })
        .collect();
    let lalo: Vec<_> = (helos + 1..=helos + lalos)
        .map(|index| {
            if index == helos + 1 {
                json!({"point_token":0x100 + u32::from(index),"spawn_point_index":index,
                    "vehicle_type_token":0x77,"registered_classes":["VehicleClass_FixedWing"],
                    "server_link":"v212_factory_class_returns_null","engine_verified":true})
            } else {
                json!({"point_token":0x100 + u32::from(index),"spawn_point_index":index,
                    "vehicle_type_token":0x66,"registered_classes":null,
                    "server_link":"v212_absent_registry_returns_null","engine_verified":true})
            }
        })
        .collect();
    json!({"format":V212_FORMAT,"schema_version":1,"source_set":"retail-v2.12",
        "retail_elf_sha256":V212.engine,"map":BAKU,"level_clv_sha256":CLV,
        "qualification":"v212_pool_census","index_basis":"server_rule","vehicle_slots_sha256":"b".repeat(64),
        "spawn_pool_bindings_sha256":"a".repeat(64),"census_sha256":["d".repeat(64),"c".repeat(64)],
        "spawn_client_entity_family":39,
        "helo":{"client_entity_family":2,"points":helo},
        "lalo":{"native_witnesses_sha256":"e".repeat(64),"registry_sha256":"f".repeat(64),
            "authored_spawns_sha256":"9".repeat(64),"factory_class_gate":4,"points":lalo}})
}

fn run(links: &Value, spawns: &SpawnCatalog, elf: &str) -> Result<AircraftPoints, String> {
    load(Ok(serde_json::to_vec(links).unwrap()), spawns, elf)
        .map(|(points, _)| points)
        .map_err(|error| error.to_string())
}

#[test]
fn v212_links_take_their_counts_from_the_census_bound_catalog() {
    // SYNTHETIC: four Helo and eight LALO points (the 2.12 Domination maps)
    // and a map with three Helo points and none LALO.
    for (helos, lalos) in [(4, 8), (3, 0)] {
        let spawns = catalog(&v212_source(helos, lalos), helos, lalos);
        let mut links = v212_links(helos, lalos);
        if lalos == 0 {
            links.as_object_mut().unwrap().remove("lalo");
        }
        let points = run(&links, &spawns, V212.engine).unwrap();
        assert_eq!(points.helos, (1..=helos).collect());
        assert_eq!(points.lalos, (helos + 1..=helos + lalos).collect());
    }
}

#[test]
fn v212_links_must_match_the_census_and_engine_identity() {
    let spawns = catalog(&v212_source(4, 8), 4, 8);
    let mismatch = Err("domination_v212_aircraft_source_mismatch".to_owned());
    assert_eq!(
        run(&v212_links(4, 8), &spawns, V1.engine).map(|_| ()),
        mismatch
    );
    for (pointer, value) in [
        ("/schema_version", json!(2)),
        ("/source_set", json!("retail-v1.0")),
        ("/retail_elf_sha256", json!(V1.engine)),
        ("/map", json!("mag_canal_final")),
        ("/level_clv_sha256", json!("f".repeat(64))),
        ("/qualification", json!("native_capture")),
        ("/index_basis", json!("v212_pool_census")),
        ("/vehicle_slots_sha256", json!("B")),
        ("/spawn_pool_bindings_sha256", json!("f".repeat(64))),
        ("/census_sha256", json!(["c".repeat(64)])),
        // A v1.0 family number labelled as the 2.12 spawn family.
        ("/spawn_client_entity_family", json!(35)),
        ("/helo/client_entity_family", json!(1)),
        ("/lalo/native_witnesses_sha256", json!("E")),
        ("/lalo/registry_sha256", json!(null)),
        ("/lalo/factory_class_gate", json!(0)),
    ] {
        let mut links = v212_links(4, 8);
        *links.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            run(&links, &spawns, V212.engine).map(|_| ()),
            mismatch,
            "{pointer}"
        );
    }
    // The spawn catalog must be census-bound on the pinned 2.12 level.
    for (pointer, value) in [
        ("/level_archive_sha256", json!("f".repeat(64))),
        ("/pool_census/engine_sha256", json!(V1.engine)),
        ("/pool_census/qualification", json!("native_capture")),
    ] {
        let mut source = v212_source(4, 8);
        *source.pointer_mut(pointer).unwrap() = value;
        let spawns = catalog(&source, 4, 8);
        assert_eq!(
            run(&v212_links(4, 8), &spawns, V212.engine).map(|_| ()),
            mismatch,
            "{pointer}"
        );
    }
}

#[test]
fn v212_helo_links_need_their_families_and_every_authored_point() {
    let spawns = catalog(&v212_source(4, 8), 4, 8);
    let helo = Err("domination_v212_helo_link_mismatch".to_owned());
    for (pointer, value) in [
        ("/helo/points/0/point_token", json!(0x999)),
        // v1.0 spawn family 35 in a 2.12 packed spawn ID.
        ("/helo/points/0/spawn_packed_id", json!("0x23800001")),
        ("/helo/points/0/object_id", json!("0x02000001")),
        // A client-created Helo carries the local flag; ours never does.
        ("/helo/points/0/object_id", json!("0x02800000")),
        // The client's Helo pool holds eight and is not checked there.
        ("/helo/points/0/slot", json!(8)),
        ("/helo/points/1/slot", json!(0)),
        ("/helo/points/0/vehicle_type_token", json!(0)),
    ] {
        let mut links = v212_links(4, 8);
        *links.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            run(&links, &spawns, V212.engine).map(|_| ()),
            helo,
            "{pointer}"
        );
    }
    let mut links = v212_links(4, 8);
    links["helo"]["points"].as_array_mut().unwrap().pop();
    assert_eq!(
        run(&links, &spawns, V212.engine).map(|_| ()),
        Err("invalid_domination_v212_aircraft_coverage".to_owned())
    );
}

#[test]
fn v212_lalo_needs_a_2_12_engine_verdict_never_the_v1_proof() {
    let spawns = catalog(&v212_source(4, 8), 4, 8);
    let unmapped = Err("domination_v212_lalo_server_link_unmapped".to_owned());
    let mut links = v212_links(4, 8);
    links.as_object_mut().unwrap().remove("lalo");
    assert_eq!(run(&links, &spawns, V212.engine).map(|_| ()), unmapped);
    for (value, verified) in [
        (Value::Null, true),
        (json!("v212_absent_registry_returns_null"), false),
        (json!("creates_vehicle"), true),
    ] {
        let mut links = v212_links(4, 8);
        links["lalo"]["points"][3]["server_link"] = value;
        links["lalo"]["points"][3]["engine_verified"] = json!(verified);
        assert_eq!(run(&links, &spawns, V212.engine).map(|_| ()), unmapped);
    }
    for proof in V1_LALO_SERVER_LINKS {
        let mut links = v212_links(4, 8);
        links["lalo"]["points"][0]["server_link"] = json!(proof);
        assert_eq!(
            run(&links, &spawns, V212.engine).map(|_| ()),
            Err("domination_v212_lalo_v1_server_link_proof".to_owned())
        );
    }
    let mut links = v212_links(4, 8);
    links["lalo"]["points"].as_array_mut().unwrap().pop();
    assert_eq!(
        run(&links, &spawns, V212.engine).map(|_| ()),
        Err("invalid_domination_v212_aircraft_coverage".to_owned())
    );
    // A verdict that disagrees with its registry facts.
    for (point, classes) in [(0, json!(null)), (1, json!(["VehicleClass_FixedWing"]))] {
        let mut links = v212_links(4, 8);
        links["lalo"]["points"][point]["registered_classes"] = classes;
        assert_eq!(
            run(&links, &spawns, V212.engine).map(|_| ()),
            Err("domination_v212_lalo_link_mismatch".to_owned()),
            "{point}"
        );
    }
    let mut links = v212_links(4, 8);
    links["lalo"]["points"][0]["point_token"] = json!(0x999);
    assert_eq!(
        run(&links, &spawns, V212.engine).map(|_| ()),
        Err("domination_v212_lalo_link_mismatch".to_owned())
    );
}

fn v1_links() -> Value {
    let point = |index: u32, spawn_type: u8, link: Option<&str>| {
        json!({"point_token":0x100 + index,"packed_family35_id":0x2380_0000 | index,
            "spawn_type":spawn_type,"server_link":link})
    };
    json!({"schema":"mag_private_retail_domination_aircraft_links_v1",
        "retail_elf_sha256":V1.engine,"initial_spawn_bindings_sha256":"a".repeat(64),
        "maps":[{"map":BAKU,
            "helo_points":(1..=4).map(|i| point(i, 4, None)).collect::<Vec<_>>(),
            "lalo_points":(5..=12).map(|i| point(i, 5,
                Some(if i % 2 == 0 {"class3_factory_returns_null"} else {"absent_registry_returns_null"})))
                .collect::<Vec<_>>()}]})
}

#[test]
fn v1_links_keep_their_counts_proofs_and_errors() {
    let spawns = catalog(
        &json!({"native_spawn_bindings_sha256":"a".repeat(64)}),
        4,
        8,
    );
    let points = run(&v1_links(), &spawns, V1.engine).unwrap();
    assert_eq!(points.helos, (1..=4).collect());
    assert_eq!(points.lalos, (5..=12).collect());
    let mut links = v1_links();
    links["maps"][0]["lalo_points"][0]["server_link"] = json!("v212_absent_registry_returns_null");
    assert_eq!(
        run(&links, &spawns, V1.engine).map(|_| ()),
        Err("domination_lalo_missing_null_server_link_proof".to_owned())
    );
    let mut links = v1_links();
    links["maps"][0]["helo_points"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert_eq!(
        run(&links, &spawns, V1.engine).map(|_| ()),
        Err("invalid_domination_aircraft_source_coverage".to_owned())
    );
    assert_eq!(
        run(&v1_links(), &spawns, V212.engine).map(|_| ()),
        Err("domination_aircraft_source_mismatch".to_owned())
    );
    // A read error still surfaces after the spawn catalog's v1.0 proof.
    let missing = load(Err(io::Error::other("missing_links")), &spawns, V1.engine);
    assert_eq!(missing.unwrap_err().to_string(), "missing_links");
    // A 2.12 spawn catalog is not a v1.0 proof.
    let v212 = catalog(&v212_source(4, 8), 4, 8);
    assert!(run(&v1_links(), &v212, V1.engine).is_err());
}
