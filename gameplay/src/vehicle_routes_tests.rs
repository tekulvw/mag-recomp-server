//! SYNTHETIC checks of the route files. Invented roads, vehicles and spawns
//! under the name of a 2.12 level; no game files.
use super::*;
use crate::retail_build::{V1, V212};
use serde_json::{Value, json};

const DIGEST: &str = "abababababababababababababababababababababababababababababababab";
pub(crate) const MAP: &str = V212.levels[0].0;
/// Where [`catalog`] parks each vehicle, by index.
pub(crate) const PARKED: [[f32; 3]; 2] = [[10., 1., 10.], [10., 1., 30.]];

/// A straight road from `start` towards +x, a point every 4 m.
pub(crate) fn road(name: &str, vehicle: u16, goal: Value, alternative: u8) -> Value {
    let z = f64::from(PARKED[usize::from(vehicle) % PARKED.len()][2]);
    json!({"name":name,"vehicle":vehicle,"kind":"escort","goal":goal,"alternative":alternative,
        "needs":[],"parked":[],"half_extents":[1.5,3.5],
        "points":(0..5).map(|n| json!([10. + 4. * f64::from(n),0.,z])).collect::<Vec<_>>()})
}
pub(crate) fn document(map: &str, routes: Vec<Value>) -> Value {
    json!({"format":FORMAT,"schema_version":1,"source_set":SOURCE_SET,"map_name":map,
        "source":{"study_sha256":DIGEST,"ground_catalog_sha256":DIGEST,"goals_sha256":DIGEST,
            "placed_structures_sha256":DIGEST},
        "routes":routes})
}
/// An Acquisition spawn catalog of [`MAP`] with one spawn, whose pool is verified.
pub(crate) fn spawns() -> Value {
    let (_, archive, clv) = V212.levels[0];
    let source = json!({"level_archive_sha256":archive,"level_clv_sha256":clv,
        "pool_census":{"qualification":crate::objective_catalog::V212_POOL_CENSUS,
            "engine_sha256":V212.engine,"layer_sha256":DIGEST}});
    json!({"format":"mag_spawn_catalog","schema_version":1,"source":source.to_string(),
        "active":{"map_name":MAP,"squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":1,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,
            "attacking_faction":0,"has_bunkers":false,"has_objectives":false},
        "maps":[{"name":MAP,"owner_faction":1,"spawn_count":2,
            "runtime_indices_verified":true,"runtime_indices_basis":"SYNTHETIC",
            "locations":(0..2).map(|n| json!({"index":n,"token":7 + n,"kind":"on_foot",
                "position":{"x":PARKED[n][0],"y":PARKED[n][1],"z":PARKED[n][2]}})).collect::<Vec<_>>(),
            "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                {"index":16,"team":1,"platoon":0,"squad":0,"faction":1,"available":[1],"default_spawn":1}]}]})
}
/// Vehicles 0 and 1 at [`PARKED`], bound to the spawn catalog of this digest.
pub(crate) fn vehicles(spawn_catalog_sha256: &str) -> Value {
    json!({"format":"mag_ground_vehicles","schema_version":1,
        "source":{"spawn_catalog_sha256":spawn_catalog_sha256,
            "native_elf_sha256":V212.engine,"index_basis":"server_rule",
            "native_binding_sha256":DIGEST,"vehicle_properties_sha256":DIGEST},
        "vehicles":(0..2).map(|n| json!({"index":n,"spawn_point_index":n,"spawn_point_token":7 + n,
            "vehicle_type_token":12345,"faction":0,"team":0,"modifier":0,"initial_state":2,
            "position":{"x":PARKED[n][0],"y":PARKED[n][1],"z":PARKED[n][2]},
            "rotation":[0.,0.,0.,1.],"health_quarter_points":600})).collect::<Vec<_>>()})
}
fn catalog(engine: &str) -> ground_vehicles::Catalog {
    let spawns = crate::spawn_catalog::SpawnCatalog::from_json(&spawns().to_string()).unwrap();
    let mut vehicles = vehicles(spawns.source_sha256().unwrap());
    vehicles["source"]["native_elf_sha256"] = json!(engine);
    ground_vehicles::Catalog::from_json(&vehicles.to_string(), &spawns).unwrap()
}
fn routes(value: &Value) -> Result<Routes, String> {
    Routes::from_json(&value.to_string()).map_err(|error| error.to_string())
}
fn names<'a>(found: impl Iterator<Item = &'a Arc<Route>>) -> Vec<&'a str> {
    found.map(|route| route.name.as_str()).collect()
}

#[test]
fn a_document_loads_and_orders_a_vehicles_roads_by_alternative() {
    let delivery = json!({"delivery":4_000_000_000_u32});
    let mut third = road("third", 1, delivery.clone(), 2);
    third["needs"] = json!([{"objective":5,"destroyed":true},{"objective":6,"destroyed":false}]);
    third["parked"] = json!([0]);
    let mut apc = road("line", 1, json!("bunker_line"), 0);
    apc["kind"] = json!("apc");
    let mut aside = road("aside", 0, json!("aside"), 0);
    aside["kind"] = json!("apc");
    let loaded = routes(&document(
        MAP,
        vec![
            third,
            road("post", 1, json!({"objective":9}), 0),
            road("second", 1, delivery.clone(), 1),
            road("first", 1, delivery.clone(), 0),
            road("other", 0, delivery, 0),
            apc,
            aside,
        ],
    ))
    .unwrap();
    let goal = Goal::Delivery(4_000_000_000);
    assert_eq!(names(loaded.to(1, goal)), ["first", "second", "third"]);
    assert_eq!(names(loaded.to(0, goal)), ["other"]);
    assert_eq!(names(loaded.to(1, Goal::Objective(9))), ["post"]);
    assert_eq!(names(loaded.to(1, Goal::BunkerLine)), ["line"]);
    assert_eq!(names(loaded.to(0, Goal::Aside)), ["aside"]);
    assert_eq!(names(loaded.to(1, Goal::Aside)), [""; 0]);
    assert_eq!(names(loaded.to(1, Goal::Delivery(9))), [""; 0]);
    assert_eq!(names(loaded.to(2, goal)), [""; 0]);
    assert_eq!(
        names(loaded.of(1)),
        ["post", "first", "line", "second", "third"]
    );
    assert_eq!(names(loaded.of(2)), [""; 0]);

    let third = loaded.named("third").unwrap();
    assert_eq!(
        (third.vehicle, third.kind, third.goal, third.alternative),
        (1, VehicleKind::Escort, goal, 2)
    );
    assert_eq!(
        third.needs,
        [(5, true), (6, false)].map(|(objective, destroyed)| Need {
            objective,
            destroyed
        })
    );
    assert_eq!(third.parked, [0]);
    assert_eq!(third.half_extents, [1.5, 3.5]);
    assert_eq!(third.points.len(), 5);
    assert_eq!(third.points[1], [14., 0., 30.]);
    assert_eq!(loaded.named("line").unwrap().kind, VehicleKind::Apc);
    assert!(loaded.named("fourth").is_none());
}

#[test]
fn a_bad_document_is_refused() {
    let goal = || json!({"objective":3});
    let good = || document(MAP, vec![road("a", 0, goal(), 0), road("b", 0, goal(), 1)]);
    routes(&good()).unwrap();
    type Edit = fn(&mut Value);
    let refused = |what: &str, error: &str, edit: Edit| {
        let mut value = good();
        edit(&mut value);
        let found = routes(&value).err().unwrap_or_default();
        assert!(found.contains(error), "{what}: {found:?}");
        // What is wrong with one road says which.
        if error.contains("vehicle_route") && !error.contains("vehicle_routes") {
            let road = value["routes"][usize::from(error.starts_with("dup"))]["name"].as_str();
            assert_eq!(
                found,
                format!("{error}: road {:?}", road.unwrap()),
                "{what}"
            );
        }
    };
    let cases: [(&str, &str, Edit); 27] = [
        ("unknown field", "unknown field", |v| v["extra"] = json!(1)),
        ("unknown route field", "unknown field", |v| {
            v["routes"][0]["width"] = json!(1);
        }),
        ("unknown goal", "unknown variant", |v| {
            v["routes"][0]["goal"] = json!("moon");
        }),
        ("format", "invalid_vehicle_routes", |v| {
            v["format"] = json!("mag_map_borders");
        }),
        ("schema", "invalid_vehicle_routes", |v| {
            v["schema_version"] = json!(2);
        }),
        ("no map", "invalid_vehicle_routes", |v| {
            v["map_name"] = json!("")
        }),
        ("digest", "invalid_vehicle_routes", |v| {
            v["source"]["study_sha256"] = json!("abc");
        }),
        (
            "source set",
            "vehicle_routes_are_not_from_retail_v212",
            |v| v["source_set"] = json!("retail-v1.0"),
        ),
        ("same name", "duplicate_vehicle_route", |v| {
            v["routes"][1]["name"] = json!("a");
        }),
        ("same road", "duplicate_vehicle_route", |v| {
            v["routes"][1]["alternative"] = json!(0);
        }),
        ("no name", "invalid_vehicle_route", |v| {
            v["routes"][0]["name"] = json!("");
        }),
        ("an Escort aside", "invalid_vehicle_route", |v| {
            v["routes"][0]["goal"] = json!("aside");
        }),
        ("one point", "invalid_vehicle_route_points", |v| {
            v["routes"][0]["points"] = json!([[10., 0., 10.]]);
        }),
        ("a step of 0.4 m", "invalid_vehicle_route_points", |v| {
            v["routes"][0]["points"][1] = json!([10.4, 0., 10.]);
        }),
        ("a step of 5.1 m", "invalid_vehicle_route_points", |v| {
            v["routes"][0]["points"] = json!([[10., 0., 10.], [15.1, 0., 10.]]);
        }),
        ("beside the world", "invalid_vehicle_route_points", |v| {
            v["routes"][0]["points"] = json!([[2.9, 0., 10.], [-0.1, 0., 10.]]);
        }),
        ("beyond the world", "invalid_vehicle_route_points", |v| {
            v["routes"][0]["points"] = json!([[10., 0., 2047.], [10., 0., 2048.5]]);
        }),
        ("no width", "invalid_vehicle_route", |v| {
            v["routes"][0]["half_extents"] = json!([0., 3.5]);
        }),
        ("a length below zero", "invalid_vehicle_route", |v| {
            v["routes"][0]["half_extents"] = json!([1.5, -3.5]);
        }),
        ("wider than any vehicle", "invalid_vehicle_route", |v| {
            v["routes"][0]["half_extents"] = json!([10.1, 3.5]);
        }),
        ("longer than any vehicle", "invalid_vehicle_route", |v| {
            v["routes"][0]["half_extents"] = json!([1.5, 1e6]);
        }),
        ("a need twice", "invalid_vehicle_route", |v| {
            v["routes"][0]["needs"] =
                json!([{"objective":5,"destroyed":true},{"objective":5,"destroyed":false}]);
        }),
        ("goes round itself", "invalid_vehicle_route", |v| {
            v["routes"][0]["parked"] = json!([1, 0]);
        }),
        ("goes round one twice", "invalid_vehicle_route", |v| {
            v["routes"][0]["parked"] = json!([1, 1]);
        }),
        ("a point of two numbers", "invalid length", |v| {
            v["routes"][0]["points"][1] = json!([14., 0.]);
        }),
        ("a missing member", "missing field", |v| {
            v["routes"][0].as_object_mut().unwrap().remove("needs");
        }),
        ("no routes", "invalid_vehicle_routes", |v| {
            v["routes"] = json!([]);
        }),
    ];
    for (what, error, edit) in cases {
        refused(what, error, edit);
    }
    // JSON has no NaN; the check below it is what keeps one out.
    for bad in [f64::NAN, f64::INFINITY] {
        for axis in 0..3 {
            let mut points = vec![[10., 0., 10.], [14., 0., 10.]];
            points[1][axis] = bad;
            assert!(!drivable(&points), "{bad} on axis {axis}");
        }
    }
}

#[test]
fn a_route_file_is_read_up_to_its_limit() {
    let path = std::env::temp_dir().join(format!("mag-synthetic-routes-{}", std::process::id()));
    let mut text = document(MAP, vec![road("a", 0, json!("bunker_line"), 0)]).to_string();
    text.push_str(&" ".repeat(MAX_BYTES as usize - text.len()));
    std::fs::write(&path, &text).unwrap();
    let fits = Routes::load(&path);
    std::fs::write(&path, text + " ").unwrap();
    let too_large = Routes::load(&path);
    std::fs::remove_file(&path).unwrap();
    assert!(fits.unwrap().named("a").is_some());
    assert_eq!(
        too_large.err().unwrap().to_string(),
        "vehicle_routes_too_large"
    );
    let missing = Routes::load(&path).err().unwrap();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
}

#[test]
fn routes_bind_only_to_their_own_map_and_vehicles() {
    let vehicles = catalog(V212.engine);
    let bound = |map: &str, route: Value| {
        routes(&document(map, vec![route]))
            .unwrap()
            .bind(MAP, &vehicles)
    };
    let shifted = |dx: f64, dy: f64, dz: f64| {
        let mut route = road("a", 1, json!("bunker_line"), 0);
        for point in route["points"].as_array_mut().unwrap() {
            for (axis, by) in [dx, dy, dz].into_iter().enumerate() {
                point[axis] = json!(point[axis].as_f64().unwrap() + by);
            }
        }
        route
    };
    assert_eq!(bound(MAP, shifted(0., 0., 0.)), Ok(()));
    // Only the ground plane counts: a vehicle's origin is above its road.
    assert_eq!(bound(MAP, shifted(2.9, -20., 0.)), Ok(()));
    let refused = |error: &str| Err(error.to_owned());
    assert_eq!(
        bound(MAP, shifted(0., 0., 3.1)),
        refused("vehicle_routes_start_elsewhere: road \"a\"")
    );
    assert_eq!(
        bound("synthetic_home_2", shifted(0., 0., 0.)),
        refused("vehicle_routes_map_mismatch")
    );
    assert_eq!(
        bound(MAP, road("a", 2, json!("bunker_line"), 0)),
        refused("vehicle_routes_unknown_vehicle: road \"a\"")
    );
    let mut round_an_unknown_one = shifted(0., 0., 0.);
    round_an_unknown_one["parked"] = json!([0, 2]);
    assert_eq!(
        bound(MAP, round_an_unknown_one),
        refused("vehicle_routes_unknown_vehicle: road \"a\"")
    );
    // Roads from the 2.12 level say nothing about vehicles of another build.
    let routes = routes(&document(MAP, vec![shifted(0., 0., 0.)])).unwrap();
    for engine in [V1.engine, DIGEST] {
        assert_eq!(
            routes.bind(MAP, &catalog(engine)),
            refused("vehicle_routes_require_retail_v212_vehicles")
        );
    }
}

#[test]
fn a_road_names_only_objectives_and_deliveries_of_its_match() {
    let checked = |goal: Value, needs: Value| {
        let mut route = road("a", 1, goal, 0);
        route["kind"] = json!("apc");
        route["needs"] = needs;
        routes(&document(MAP, vec![route]))
            .unwrap()
            .check_objectives(|index| index == 4, |token| token == 4_000_000_000)
    };
    let need = |objective: u16| json!([{"objective":objective,"destroyed":true}]);
    for (goal, needs) in [
        (json!("bunker_line"), json!([])),
        (json!("aside"), json!([])),
        (json!({"objective":4}), need(4)),
        (json!({"delivery":4_000_000_000_u32}), need(4)),
    ] {
        assert_eq!(checked(goal, needs), Ok(()));
    }
    for (goal, needs, error) in [
        (json!("bunker_line"), need(5), "unknown_objective"),
        (json!({"objective":5}), json!([]), "unknown_objective"),
        (json!({"delivery":4}), json!([]), "unknown_delivery"),
    ] {
        assert_eq!(
            checked(goal, needs),
            Err(format!("vehicle_routes_{error}: road \"a\""))
        );
    }
}
