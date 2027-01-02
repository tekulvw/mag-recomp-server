//! Synthetic Horizon reserve payload. Internally tagged enums can buffer map
//! keys as strings, so exercise the actual request decoder at this boundary.
use mag_gameplay::Request;
use serde_json::json;

#[test]
fn nonempty_career_totals_survive_bridge_admission() {
    let sample = json!({
        "v": 2, "op":"reserve", "request_id":"synthetic-admission",
        "reservation_id":"synthetic-reservation", "world_id":1, "player_id":0,
        "account_id":1, "session_key":"synthetic", "access_key":"synthetic",
        "character":{
            "name":"Synthetic", "faction":1, "head":0, "voice":0, "universe_id":26,
            "award_career":{"totals":{"14":125,"19":3},"medals":[6,66]}
        }
    });
    let Request::Reserve { character, .. } =
        serde_json::from_slice(&serde_json::to_vec(&sample).unwrap()).unwrap()
    else {
        panic!("expected a reservation");
    };
    assert_eq!(
        serde_json::to_value(character.award_career).unwrap(),
        sample["character"]["award_career"]
    );
}
