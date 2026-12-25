//! SYNTHETIC checks of the border files. Invented outlines and spawns; no
//! game files.
use super::*;
use serde_json::{Value, json};

const DIGEST: &str = "abababababababababababababababababababababababababababababababab";

/// A border document with one outline per team.
pub(crate) fn document(map: &str, outlines: &[Vec<[f64; 2]>]) -> Value {
    let borders: Vec<_> = outlines
        .iter()
        .enumerate()
        .map(|(team, outline)| {
            json!({"team":team,"path_token":team + 1,"source_record_sha256":DIGEST,
                "outline_xz":outline})
        })
        .collect();
    json!({"format":FORMAT,"schema_version":1,"source_set":SOURCE_SET,"map_name":map,
        "source":{"level_archive_sha256":DIGEST,"level_clv_sha256":DIGEST},"borders":borders})
}
pub(crate) fn square(low: f64, high: f64) -> Vec<[f64; 2]> {
    vec![[low, low], [high, low], [high, high], [low, high]]
}
fn borders(value: Value) -> Result<Borders, String> {
    Borders::from_json(&value.to_string()).map_err(|error| error.to_string())
}
/// Two on-foot spawns, one per side; with `drop`, a parachute line running
/// 70 m towards +x that an objective opens for the attackers.
fn spawns(squads: [[f32; 2]; 2], drop: Option<[f32; 2]>) -> SpawnCatalog {
    let mut locations: Vec<_> = squads
        .iter()
        .enumerate()
        .map(|(index, [x, z])| {
            json!({"index":index,"token":7 + index,"kind":"on_foot","position":{"x":x,"y":0.,"z":z}})
        })
        .collect();
    let mut forward = Vec::new();
    if let Some([x, z]) = drop {
        locations.push(
            json!({"index":2,"token":9,"kind":"parachute","active":false,
            "position":{"x":x,"y":50.,"z":z},
            "parachute":{"forward":[1.,0.,0.],"spacing_m":10.,"yaw":256}}),
        );
        forward.push(json!({"objective_index":0,"squad_index":0,"spawn_point_index":2}));
    }
    SpawnCatalog::from_json(
        &json!({"format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC",
            "active":{"map_name":"synthetic_field","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":{"game_type":0,"auto_assign_teams":true,"team_capacity":8,"squad_capacity":8,
                "attacking_faction":0,"has_bunkers":false,"has_objectives":true},
            "maps":[{"name":"synthetic_field","owner_faction":1,"spawn_count":locations.len(),
                "runtime_indices_verified":true,"runtime_indices_basis":"SYNTHETIC",
                "locations":locations,"forward_spawns":forward,
                "squads":[
                    {"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
                    {"index":16,"team":1,"platoon":0,"squad":0,"faction":1,"available":[1],"default_spawn":1}]}]})
        .to_string(),
    )
    .unwrap()
}

#[test]
fn each_team_has_its_own_outline() {
    let borders = borders(document(
        "synthetic_field",
        &[square(100., 200.), square(150., 300.)],
    ))
    .unwrap();
    for (x, z, attacker, defender) in [
        (120., 120., false, true),
        (180., 180., false, false),
        (250., 250., true, false),
        (99.9, 120., true, true),
        (301., 301., true, true),
        // Beside the outline, on the height of a corner.
        (90., 100., true, true),
        (90., 200., true, true),
    ] {
        assert_eq!(borders.outside(0, x, z), attacker, "{x} {z}");
        assert_eq!(borders.outside(1, x, z), defender, "{x} {z}");
    }
}

#[test]
fn a_notch_in_the_outline_is_outside_in_either_drawing_direction() {
    // A U: the notch runs down between x 140 and 160 to z 120.
    let mut outline = vec![
        [100., 100.],
        [200., 100.],
        [200., 200.],
        [160., 200.],
        [160., 120.],
        [140., 120.],
        [140., 200.],
        [100., 200.],
    ];
    for _ in 0..2 {
        let one = borders(document(
            "synthetic_field",
            &[outline.clone(), square(1., 2.)],
        ))
        .unwrap();
        for (x, z, outside) in [
            (120., 180., false),
            (180., 180., false),
            (150., 110., false),
            (150., 130., true),
            (150., 199., true),
            (150., 210., true),
        ] {
            assert_eq!(one.outside(0, x, z), outside, "{x} {z}");
        }
        outline.reverse();
    }
}

#[test]
fn malformed_borders_are_refused() {
    let good = document("synthetic_field", &[square(1., 9.), square(1., 9.)]);
    assert!(borders(good.clone()).is_ok());
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut value = good.clone();
        change(&mut value);
        borders(value).unwrap_err()
    };
    assert_eq!(
        refused(&|v| v["source_set"] = json!("retail-v1.0")),
        "map_border_is_not_from_retail_v212"
    );
    assert_eq!(
        refused(&|v| v["format"] = json!("other")),
        "invalid_map_border"
    );
    assert_eq!(
        refused(&|v| v["borders"][1]["team"] = json!(0)),
        "invalid_map_border"
    );
    assert_eq!(
        refused(&|v| v["source"]["level_clv_sha256"] = json!("ab")),
        "invalid_map_border"
    );
    for outline in [
        json!([[1., 1.], [2., 2.]]),
        json!([[1., 1.], [1., 2.], [1., 3.]]),
        json!([[1., 1.], [2., 2.], [2049., 3.]]),
        json!([[-1., 1.], [2., 2.], [3., 1.]]),
    ] {
        assert_eq!(
            refused(&|v| v["borders"][0]["outline_xz"] = outline.clone()),
            "invalid_map_border_outline"
        );
    }
    assert!(refused(&|v| v["extra"] = json!(1)).contains("unknown field"));
}

#[test]
fn a_border_binds_only_to_its_map_its_teams_and_spawns_inside() {
    let both =
        |map: &str| borders(document(map, &[square(100., 200.), square(300., 400.)])).unwrap();
    let inside = spawns([[150., 150.], [350., 350.]], None);
    assert_eq!(both("synthetic_field").bind(&inside), Ok(()));
    assert_eq!(
        both("synthetic_other").bind(&inside),
        Err("map_border_map_mismatch")
    );
    let one = borders(document("synthetic_field", &[square(100., 400.)])).unwrap();
    assert_eq!(one.bind(&inside), Err("map_border_team_count_mismatch"));
    // The defenders' spawn is inside the other team's outline only.
    assert_eq!(
        both("synthetic_field").bind(&spawns([[150., 150.], [150., 150.]], None)),
        Err("map_border_excludes_a_spawn")
    );
    // Every place in a parachute line counts, not just the first.
    assert_eq!(
        both("synthetic_field").bind(&spawns([[150., 150.], [350., 350.]], Some([125., 150.]))),
        Ok(())
    );
    assert_eq!(
        both("synthetic_field").bind(&spawns([[150., 150.], [350., 350.]], Some([135., 150.]))),
        Err("map_border_excludes_a_spawn")
    );
}
