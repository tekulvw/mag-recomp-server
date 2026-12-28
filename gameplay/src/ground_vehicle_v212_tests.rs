//! 2.12 ground shapes from synthetic sources: server numbers, counts taken from
//! the catalog's own sources, and the 2.12 APC seats (5..=15, capacity 11).
use super::*;
use crate::retail_build::V212;

const LAYER: &str = "9999999999999999999999999999999999999999999999999999999999999999";
const BINDING: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const V212_SEATS: std::ops::RangeInclusive<u8> = 5..=15;

/// A vehicle index that is neither contiguous nor in spawn-point order.
fn slot(point: u16) -> u16 {
    (point * 7 + 3) % 32
}

fn level(map: &str) -> (&'static str, &'static str) {
    V212.levels
        .iter()
        .find(|(name, _, _)| *name == map)
        .map(|(_, archive, clv)| (*archive, *clv))
        .unwrap()
}

/// SYNTHETIC spawn provenance of a census-bound 2.12 spawn catalog.
fn census_source(map: &str, census: bool, binding: Option<&str>) -> String {
    let (archive, clv) = level(map);
    let mut source = json!({"level_archive_sha256":archive,"level_clv_sha256":clv});
    if census {
        source["pool_census"] = json!({"qualification":"v212_pool_census","engine_sha256":V212.engine,
            "layer_sha256":LAYER,"format":"mag_v212_spawn_pool_bindings",
            "census_sha256":["c".repeat(64)],"joiner":"tools/extraction/join-v212-pool-census.py"});
    }
    if let Some(binding) = binding {
        source["domination_ground_sources_sha256"] = json!(binding);
    }
    source.to_string()
}

fn name_map(spawn: &mut Value, map: &str) {
    spawn["active"]["map_name"] = json!(map);
    spawn["maps"][0]["name"] = json!(map);
}

/// SYNTHETIC 2.12 Domination: `apcs` APC passenger points and as many motor
/// pools, each vehicle at the index of its point.
fn domination(apcs: u16, source: String, map: &str) -> (SpawnCatalog, Value) {
    let count = apcs * 2;
    let mut spawn = apc_spawn_json(1);
    spawn["match_profile"]["game_type"] = json!(2);
    name_map(&mut spawn, map);
    spawn["source"] = json!(source);
    spawn["active"]["default_spawn"] = json!(0);
    spawn["active"]["available"] = json!([0, 1]);
    for squad in spawn["maps"][0]["squads"].as_array_mut().unwrap() {
        squad["default_spawn"] = json!(0);
        squad["available"] = json!([0, 1]);
    }
    spawn["maps"][0]["spawn_count"] = json!(count);
    spawn["maps"][0]["locations"] = json!(
        (0..count)
            .map(|index| json!({"index":index,"token":1000+index,
                "kind":if index < apcs {"vehicle_passenger"} else {"unsupported"},
                "position":{"x":100.,"y":3.,"z":100.}}))
            .collect::<Vec<_>>()
    );
    let spawns = spawns_from_value(spawn);
    let template = json!({"spawn_point_index":0,"spawn_point_token":1000,
        "vehicle_type_token":12345,"faction":1,"team":0,"modifier":0,
        "position":{"x":100.,"y":3.,"z":100.},"rotation":[0.,0.,0.,1.],
        "health_quarter_points":800});
    let vehicles: Vec<_> = (0..count)
        .map(|point| {
            let mut vehicle = template.clone();
            vehicle["index"] = json!(slot(point));
            vehicle["spawn_point_index"] = json!(point);
            vehicle["spawn_point_token"] = json!(1000 + point);
            if point < apcs {
                vehicle["passenger_seats"] = json!(V212_SEATS.collect::<Vec<_>>());
                vehicle["maximum_occupancy"] = json!(11);
                vehicle["passenger_exit_candidates"] =
                    json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}]);
            } else {
                vehicle["team"] = json!(1);
                vehicle["faction"] = json!(2);
            }
            vehicle
        })
        .collect();
    let value = json!({"format":"mag_ground_vehicles","schema_version":1,
        "source":{"spawn_catalog_sha256":spawns.source_sha256().unwrap(),
            "native_elf_sha256":V212.engine,"index_basis":"server_rule","native_binding_sha256":BINDING,
            "vehicle_properties_sha256":"c".repeat(64),
            "creation_scope":"native_domination_vehicle_source_points"},
        "vehicles":vehicles,
        "vehicle_sources":(0..count).map(|point| json!({
            "vehicle_index":slot(point),"spawn_point_index":point,"spawn_point_token":1000+point,
            "vehicle_type_token":12345,"spawn_type":if point < apcs {3} else {7},
            "user_class":u8::from(point >= apcs),"source_family":35,"authored_active":true,
            "team":u8::from(point >= apcs)})).collect::<Vec<_>>(),
        "passenger_spawns":(0..apcs).map(|point| json!({
            "spawn_point_index":point,"spawn_point_token":1000+point,"vehicle_index":slot(point)
        })).collect::<Vec<_>>(),
        "seat_visibility":{"archive_sha256":V212.game_archive,"registry_member_sha256":"2".repeat(64),
            "vehicles":(0..apcs).map(|point| json!({
                "vehicle_index":slot(point),"properties_member_sha256":"3".repeat(64),
                "seats":V212_SEATS.map(|seat| json!({"seat":seat,"occupant_visible":false}))
                    .collect::<Vec<_>>()})).collect::<Vec<_>>()}});
    (spawns, value)
}

pub(super) fn canal(apcs: u16) -> (SpawnCatalog, Value) {
    domination(
        apcs,
        census_source("mag_canal_final", true, Some(BINDING)),
        "mag_canal_final",
    )
}

fn load(spawns: &SpawnCatalog, value: &Value) -> Result<Catalog, String> {
    Catalog::from_json(&value.to_string(), spawns).map_err(|error| error.to_string())
}

/// Every APC gets driver seat 0 and the mount policy driving requires.
pub(super) fn with_drivers(value: &mut Value, apcs: u16) {
    value["driver_seats"] = json!(
        (0..apcs)
            .map(|point| json!({"vehicle_index":slot(point),"seat":0,"maximum_speed_mps":25.}))
            .collect::<Vec<_>>()
    );
    for point in 0..apcs {
        let vehicle = &mut value["vehicles"][usize::from(point)];
        vehicle["maximum_mount_distance_m"] = json!(8.);
        vehicle["maximum_mount_position_age_ms"] = json!(750);
        value["seat_visibility"]["vehicles"][usize::from(point)]["seats"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"seat":0,"occupant_visible":false}));
    }
}

/// The 2.12 APC seats replaced by the v1.0 layout (2..=9, capacity 8).
fn with_v1_apc_seats(value: &mut Value, apcs: u16, driver: bool) {
    for point in 0..apcs {
        let vehicle = &mut value["vehicles"][usize::from(point)];
        vehicle["passenger_seats"] = json!((2..=9).collect::<Vec<_>>());
        vehicle["maximum_occupancy"] = json!(8);
        value["seat_visibility"]["vehicles"][usize::from(point)]["seats"] = json!(
            std::iter::once(0)
                .filter(|_| driver)
                .chain(2..=9)
                .map(|seat| json!({"seat":seat,"occupant_visible":false}))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn v212_domination_takes_indices_and_counts_from_its_sources() {
    for apcs in [8, 6, 3] {
        let (spawns, value) = canal(apcs);
        let catalog = load(&spawns, &value).unwrap();
        assert_eq!(catalog.creations().count(), usize::from(apcs * 2));
        for point in 0..apcs {
            let apc = catalog.passenger_vehicle(point).unwrap();
            assert_eq!(apc.index, slot(point));
            assert!(apc.passenger_seats.iter().copied().eq(V212_SEATS));
            assert_eq!(apc.maximum_occupancy, Some(11));
            assert_eq!(
                catalog.source_spawn_type(catalog.vehicle(slot(apcs + point)).unwrap()),
                Some(7)
            );
        }
        // The same sources under a v1.0 premise keep the v1.0 errors: sixteen
        // vehicles in native first-free spawn order.
        let mut v1 = value.clone();
        v1["source"]["native_elf_sha256"] = json!("a".repeat(64));
        v1["source"].as_object_mut().unwrap().remove("index_basis");
        let expected = if apcs == 8 {
            "invalid_domination_ground_vehicle_load_order"
        } else {
            "incomplete_domination_ground_vehicle_population"
        };
        assert_eq!(load(&spawns, &v1).unwrap_err(), expected, "{apcs}");
    }
    let (spawns, value) = canal(8);
    // A passenger spawn without its APC, or an extra creation, is incomplete.
    let mut missing = value.clone();
    missing["passenger_spawns"].as_array_mut().unwrap().pop();
    assert!(load(&spawns, &missing).is_err());
    let mut unsourced = value.clone();
    unsourced["vehicle_sources"].as_array_mut().unwrap().pop();
    assert_eq!(
        load(&spawns, &unsourced).unwrap_err(),
        "incomplete_domination_ground_vehicle_population"
    );
    let mut no_apc = value.clone();
    for source in no_apc["vehicle_sources"].as_array_mut().unwrap() {
        source["spawn_type"] = json!(7);
    }
    assert!(load(&spawns, &no_apc).is_err());
}

#[test]
fn v212_domination_requires_the_census_bound_spawn_catalog_and_its_ground_source() {
    const ERROR: &str = "ground_vehicles_require_v212_census_spawn_catalog";
    for (source, map) in [
        // No pool census.
        (
            census_source("mag_canal_final", false, Some(BINDING)),
            "mag_canal_final",
        ),
        // Another ground source than the one the spawn catalog was bound with.
        (
            census_source("mag_canal_final", true, Some(&"e".repeat(64))),
            "mag_canal_final",
        ),
        (
            census_source("mag_canal_final", true, None),
            "mag_canal_final",
        ),
        // The level of another map.
        (
            census_source("mag_baku_final", true, Some(BINDING)),
            "mag_canal_final",
        ),
        ("SYNTHETIC unbound".into(), "mag_canal_final"),
    ] {
        let (spawns, value) = domination(8, source, map);
        assert_eq!(load(&spawns, &value).unwrap_err(), ERROR);
    }
    let (spawns, mut value) = canal(8);
    value["source"]["source_set"] = json!("retail-v2.12");
    load(&spawns, &value).unwrap();
    for (engine, set) in [(V212.engine, "retail-v1.0"), ("a", "retail-v2.12")] {
        let mut crossed = value.clone();
        crossed["source"]["source_set"] = json!(set);
        crossed["source"]["native_elf_sha256"] = json!(engine.repeat(64 / engine.len()));
        assert_eq!(
            load(&spawns, &crossed).unwrap_err(),
            "invalid_ground_vehicle_provenance"
        );
    }
}

fn gunports(catalog: &Catalog, index: u16) -> Vec<u32> {
    (0..=16)
        .filter(|seat| catalog.is_unserved_gunport(index, *seat))
        .collect()
}

#[test]
fn v212_domination_drivers_take_the_2_12_apc_seats() {
    for apcs in [8, 5] {
        let (spawns, mut value) = canal(apcs);
        with_drivers(&mut value, apcs);
        let catalog = load(&spawns, &value).unwrap();
        for point in 0..apcs {
            assert_eq!(catalog.driver_seat(slot(point)).unwrap().seat, 0);
            assert_eq!(gunports(&catalog, slot(point)), [2, 3, 4]);
        }
        assert!(gunports(&catalog, slot(apcs)).is_empty(), "motor pool");
        let mut partial = value.clone();
        partial["driver_seats"].as_array_mut().unwrap().pop();
        assert_eq!(
            load(&spawns, &partial).unwrap_err(),
            "incomplete_domination_ground_vehicle_population"
        );
        let mut v1_seats = value.clone();
        with_v1_apc_seats(&mut v1_seats, apcs, true);
        assert_eq!(
            load(&spawns, &v1_seats).unwrap_err(),
            "invalid_domination_ground_driver_passenger_policy"
        );
    }
}

/// The spawn pool of [`acquisition_crew`], whose points follow the squads' 16.
pub(super) fn acquisition_crew_spawns(apcs: u16, escorts: u16, census: bool) -> Value {
    let mut spawn = acquisition_entry::acquisition_spawns();
    name_map(&mut spawn, "mag_voz_final");
    let (archive, clv) = level("mag_voz_final");
    let mut source = json!({"level_archive_sha256":archive,"level_clv_sha256":clv});
    if census {
        source["pool_census"] = json!({"qualification":"v212_pool_census",
            "engine_sha256":V212.engine,"layer_sha256":BINDING});
    }
    spawn["source"] = json!(source.to_string());
    let total = apcs + escorts;
    spawn["maps"][0]["spawn_count"] = json!(16 + total);
    let points = spawn["maps"][0]["locations"].as_array_mut().unwrap();
    for row in 0..total {
        let apc = row >= escorts;
        let point = 16 + row;
        points.push(
            json!({"index":point,"token":1000 + point,"position":{"x":100.,"y":3.,"z":100.},
            "kind":if apc {"vehicle_passenger"} else {"unsupported"},"active":apc}),
        );
    }
    spawn
}

/// SYNTHETIC 2.12 Acquisition crew: Escorts and APCs at census slots that do
/// not start with the APCs, `apcs` APCs and `escorts` Escorts.
pub(super) fn acquisition_crew(apcs: u16, escorts: u16, census: bool) -> (SpawnCatalog, Value) {
    let spawn = acquisition_crew_spawns(apcs, escorts, census);
    let total = apcs + escorts;
    let (mut creations, mut sources, mut drivers, mut passengers, mut visibility) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for row in 0..total {
        // Escorts first: the APCs sit at the last slots.
        let apc = row >= escorts;
        let index = row * 3 + 1;
        let point = 16 + row;
        let token = 1000 + point;
        let seats: Vec<u8> = if apc {
            V212_SEATS.collect()
        } else {
            Vec::new()
        };
        let mut vehicle = json!({"index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":12345,"faction":1,"team":0,"modifier":0,
            "position":{"x":100.,"y":3.,"z":100.},"rotation":[0.,0.,0.,1.],
            "health_quarter_points":800,"initial_state":if apc {2} else {0},
            "maximum_mount_distance_m":8.,"maximum_mount_position_age_ms":750,
            "passenger_exit_candidates":[{"position_offset":[3.,0.,0.],"ranking_offset":[3.,0.,0.]}],
            "passenger_seats":seats});
        if apc {
            vehicle["maximum_occupancy"] = json!(11);
            passengers.push(json!({"vehicle_index":index,"spawn_point_index":point,
                "spawn_point_token":token}));
        }
        visibility.push(
            json!({"vehicle_index":index,"properties_member_sha256":"d".repeat(64),
            "seats":std::iter::once(0).chain(seats).map(|seat|
                json!({"seat":seat,"occupant_visible":false})).collect::<Vec<_>>()}),
        );
        creations.push(vehicle);
        sources.push(json!({"vehicle_index":index,"spawn_point_index":point,
            "spawn_point_token":token,"vehicle_type_token":12345,
            "spawn_type":if apc {3} else {9},"user_class":u8::from(!apc),"source_family":35,
            "authored_active":apc,"team":0}));
        drivers.push(json!({"vehicle_index":index,"seat":0,"maximum_speed_mps":25.}));
    }
    let spawns = spawns_from_value(spawn);
    let value = json!({"format":"mag_ground_vehicles","schema_version":2,
        "source":{"spawn_catalog_sha256":spawns.source_sha256().unwrap(),
            "native_elf_sha256":V212.engine,"index_basis":"server_rule","native_binding_sha256":BINDING,
            "vehicle_properties_sha256":"c".repeat(64),"creation_scope":"native_vehicle_source_points"},
        "vehicles":creations,"vehicle_sources":sources,"driver_seats":drivers,
        "passenger_spawns":passengers,
        "seat_visibility":{"archive_sha256":V212.game_archive,"registry_member_sha256":"f".repeat(64),
            "vehicles":visibility}});
    (spawns, value)
}

#[test]
fn v212_acquisition_crew_takes_its_roster_and_slots_from_its_sources() {
    for (apcs, escorts) in [(4, 4), (3, 2)] {
        let (spawns, value) = acquisition_crew(apcs, escorts, true);
        let crew = load(&spawns, &value).unwrap();
        assert!(crew.has_acquisition_apc_crew());
        // The first APC sits past slot 4 and keeps the 2.12 passenger seats.
        let first_apc = escorts * 3 + 1;
        assert!(first_apc >= 4);
        let apc = crew.vehicle(first_apc).unwrap();
        assert_eq!(crew.source_spawn_type(apc), Some(3));
        assert!(apc.passenger_seats.iter().copied().eq(V212_SEATS));
        assert_eq!(crew.source_spawn_type(crew.vehicle(1).unwrap()), Some(9));
        assert_eq!(crew.driver_seat(1).unwrap().seat, 0);
        assert_eq!(gunports(&crew, first_apc), [2, 3, 4]);
        assert!(gunports(&crew, 1).is_empty(), "an Escort has none");

        let mut v1_seats = value.clone();
        for row in escorts..apcs + escorts {
            let row = usize::from(row);
            v1_seats["vehicles"][row]["passenger_seats"] = json!((2..=9).collect::<Vec<_>>());
            v1_seats["vehicles"][row]["maximum_occupancy"] = json!(8);
            v1_seats["seat_visibility"]["vehicles"][row]["seats"] = json!(
                std::iter::once(0)
                    .chain(2..=9)
                    .map(|seat| json!({"seat":seat,"occupant_visible":false}))
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(
            load(&spawns, &v1_seats).unwrap_err(),
            "invalid_acquisition_apc_crew_seats"
        );
        let mut undriven = value.clone();
        undriven["driver_seats"].as_array_mut().unwrap().remove(0);
        assert_eq!(
            load(&spawns, &undriven).unwrap_err(),
            "invalid_acquisition_apc_crew_scope"
        );
        // The v1.0 premise keeps the v1.0 roster of eight crews.
        let mut v1 = value.clone();
        v1["source"]["native_elf_sha256"] = json!("a".repeat(64));
        assert!(load(&spawns, &v1).is_err());
    }
    // Every 2.12 index is our server's own; a catalog must say so.
    let (spawns, mut value) = acquisition_crew(4, 4, true);
    value["source"]
        .as_object_mut()
        .unwrap()
        .remove("index_basis");
    assert_eq!(
        load(&spawns, &value).unwrap_err(),
        "ground_vehicles_require_v212_server_numbering"
    );
    let (spawns, value) = acquisition_crew(4, 4, false);
    assert_eq!(
        load(&spawns, &value).unwrap_err(),
        "ground_vehicles_require_v212_census_spawn_catalog"
    );
    // An APC roster needs at least one Escort crew beside it.
    let (spawns, value) = acquisition_crew(2, 0, true);
    assert_eq!(
        load(&spawns, &value).unwrap_err(),
        "invalid_acquisition_apc_crew_roster"
    );
}

/// Every motor-pool truck gets the 2.12 truck crew: the driver in seat 0, the
/// passengers in 2..=9 and room for four.
pub(super) fn with_trucks(value: &mut Value) {
    let trucks: Vec<u64> = value["vehicle_sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|source| source["spawn_type"] == 7)
        .map(|source| source["vehicle_index"].as_u64().unwrap())
        .collect();
    for vehicle in value["vehicles"].as_array_mut().unwrap() {
        if !trucks.contains(&vehicle["index"].as_u64().unwrap()) {
            continue;
        }
        vehicle["passenger_seats"] = json!((2..=9).collect::<Vec<_>>());
        vehicle["maximum_occupancy"] = json!(4);
        vehicle["maximum_mount_distance_m"] = json!(8.);
        vehicle["maximum_mount_position_age_ms"] = json!(750);
        vehicle["passenger_exit_candidates"] =
            json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}]);
    }
    for index in trucks {
        value["driver_seats"]
            .as_array_mut()
            .unwrap()
            .push(json!({"vehicle_index":index,"seat":0,"maximum_speed_mps":25.}));
        value["seat_visibility"]["vehicles"]
            .as_array_mut()
            .unwrap()
            .push(
                json!({"vehicle_index":index,"properties_member_sha256":"4".repeat(64),
                "seats":std::iter::once(0).chain(2..=9).map(|seat|
                    json!({"seat":seat,"occupant_visible":false})).collect::<Vec<_>>()}),
            );
    }
}

/// [`acquisition_crew`] with `trucks` operational motor-pool vehicles of the
/// defenders behind the other rows.
pub(super) fn acquisition_with_trucks(
    apcs: u16,
    escorts: u16,
    trucks: u16,
) -> (SpawnCatalog, Value) {
    let mut spawn = acquisition_crew_spawns(apcs, escorts, true);
    let first = apcs + escorts;
    let points = spawn["maps"][0]["locations"].as_array_mut().unwrap();
    for row in first..first + trucks {
        points.push(
            json!({"index":16 + row,"token":1016 + row,"kind":"unsupported","active":true,
            "position":{"x":100.,"y":3.,"z":100.}}),
        );
    }
    spawn["maps"][0]["spawn_count"] = json!(16 + first + trucks);
    let spawns = spawns_from_value(spawn);
    let (_, mut value) = acquisition_crew(apcs, escorts, true);
    value["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    for row in first..first + trucks {
        let (index, point, token) = (row * 3 + 1, 16 + row, 1016 + row);
        value["vehicles"].as_array_mut().unwrap().push(
            json!({"index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":777,"faction":0,"team":1,"modifier":0,
            "position":{"x":100.,"y":3.,"z":100.},"rotation":[0.,0.,0.,1.],
            "health_quarter_points":800,"initial_state":2}),
        );
        value["vehicle_sources"].as_array_mut().unwrap().push(
            json!({"vehicle_index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":777,"spawn_type":7,"user_class":1,"source_family":35,
            "authored_active":true,"team":1}),
        );
    }
    (spawns, value)
}

fn trucks(catalog: &Catalog) -> Vec<u16> {
    catalog
        .creations()
        .filter(|vehicle| catalog.source_spawn_type(vehicle) == Some(7))
        .map(|vehicle| vehicle.index)
        .collect()
}

#[test]
fn v212_trucks_are_crewed_all_together_or_not_at_all() {
    let mut domination = canal(8);
    with_drivers(&mut domination.1, 8);
    for (spawns, plain) in [domination, acquisition_with_trucks(3, 2, 4)] {
        let catalog = load(&spawns, &plain).unwrap();
        assert!(!catalog.has_truck_crews());
        for index in trucks(&catalog) {
            assert!(catalog.driver_seat(index).is_none());
            assert!(catalog.vehicle(index).unwrap().passenger_seats.is_empty());
        }

        let mut value = plain.clone();
        with_trucks(&mut value);
        let catalog = load(&spawns, &value).unwrap();
        assert!(catalog.has_truck_crews());
        assert!(!trucks(&catalog).is_empty());
        for index in trucks(&catalog) {
            assert_eq!(catalog.driver_seat(index).unwrap().seat, 0);
            assert_eq!(catalog.vehicle(index).unwrap().maximum_occupancy, Some(4));
            assert!(gunports(&catalog, index).is_empty());
        }

        // One truck without its driver, without visibility, or with other seats.
        let mut partial = value.clone();
        partial["driver_seats"].as_array_mut().unwrap().pop();
        assert_eq!(
            load(&spawns, &partial).unwrap_err(),
            "invalid_ground_truck_crews"
        );
        let mut unseen = value.clone();
        unseen.as_object_mut().unwrap().remove("seat_visibility");
        assert_eq!(
            load(&spawns, &unseen).unwrap_err(),
            "invalid_ground_truck_crews"
        );
        let last = value["vehicles"].as_array().unwrap().len() - 1;
        let mut crowded = value.clone();
        crowded["vehicles"][last]["maximum_occupancy"] = json!(5);
        assert_eq!(
            load(&spawns, &crowded).unwrap_err(),
            "invalid_ground_truck_seats"
        );
    }
}

/// Seats for the trucks' passengers, and nobody who may drive them.
fn with_truck_passengers_alone(value: &mut Value) {
    let drivers = value["driver_seats"].clone();
    with_trucks(value);
    value["driver_seats"] = drivers;
    for vehicle in value["seat_visibility"]["vehicles"].as_array_mut().unwrap() {
        if vehicle["properties_member_sha256"] == "4".repeat(64) {
            vehicle["seats"].as_array_mut().unwrap().remove(0);
        }
    }
}

/// An Acquisition with trucks as v1.0 data: its APC seats, its executable.
fn v1_acquisition_with_trucks() -> (SpawnCatalog, Value) {
    let (spawns, mut value) = acquisition_with_trucks(4, 4, 2);
    value["source"]["native_elf_sha256"] = json!("a".repeat(64));
    for row in 4..8 {
        let vehicle = &mut value["vehicles"][row];
        vehicle["passenger_seats"] = json!((2..=9).collect::<Vec<_>>());
        vehicle["maximum_occupancy"] = json!(8);
        value["seat_visibility"]["vehicles"][row]["seats"] = json!(
            std::iter::once(0)
                .chain(2..=9)
                .map(|seat| json!({"seat":seat,"occupant_visible":false}))
                .collect::<Vec<_>>()
        );
    }
    (spawns, value)
}

#[test]
fn v1_trucks_have_no_crews() {
    let (engine, domination) = super::domination_ground_driver::driver_setup(0);
    for ((spawns, mut value), error) in [
        (
            (engine.spawn_catalog.unwrap(), domination),
            "incomplete_domination_ground_vehicle_population",
        ),
        (
            v1_acquisition_with_trucks(),
            "invalid_acquisition_apc_crew_scope",
        ),
    ] {
        load(&spawns, &value).unwrap();
        with_trucks(&mut value);
        assert_eq!(load(&spawns, &value).unwrap_err(), error);
    }
}

/// Without a driver seat a truck takes nobody, in either build and mode.
#[test]
fn trucks_take_no_passengers_without_their_crews() {
    let (engine, v1_domination) = super::domination_apc_setup();
    for (name, (spawns, mut value)) in [
        ("2.12 Domination without drivers", canal(8)),
        ("2.12 Acquisition", acquisition_with_trucks(3, 2, 4)),
        (
            "v1.0 Domination without drivers",
            (engine.spawn_catalog.unwrap(), v1_domination),
        ),
        ("v1.0 Acquisition", v1_acquisition_with_trucks()),
    ] {
        if value["driver_seats"].is_null() {
            value["driver_seats"] = json!([]);
        }
        load(&spawns, &value).expect(name);
        with_truck_passengers_alone(&mut value);
        assert_eq!(
            load(&spawns, &value).unwrap_err(),
            "ground_truck_passengers_need_crews",
            "{name}"
        );
    }
}

#[test]
fn v212_domination_truck_seats_need_drivers_beside_the_apcs() {
    let (spawns, mut value) = canal(8);
    value["driver_seats"] = json!([]);
    with_trucks(&mut value);
    // Trucks alone: the APCs have no drivers.
    assert_eq!(
        load(&spawns, &value).unwrap_err(),
        "incomplete_domination_ground_vehicle_population"
    );
    // Drivers for the APCs, passenger seats alone for the trucks.
    let (spawns, mut value) = canal(8);
    with_drivers(&mut value, 8);
    let drivers = value["driver_seats"].clone();
    with_trucks(&mut value);
    value["driver_seats"] = drivers;
    assert_eq!(
        load(&spawns, &value).unwrap_err(),
        "invalid_domination_ground_driver_passenger_policy"
    );
}
