//! Synthetic 1793 ground blasts through the deployable tick and audit.
use super::*;
use crate::{
    acquisition_frag_ground::{Catalog as Areas, Scope},
    domination_structural_world::acquisition_frag_ground_damage::domination_tests,
    ground_seats::PassengerSeat,
    manual_ground_repair_domination_tests::add_peer,
    skill_catalog::SkillCatalog,
    wire_profile::WireProfileCatalog,
};
use std::sync::Arc;

fn dialect() -> Dialect {
    Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("ground"), None, None)
            .unwrap(),
    )
}

fn scene(kind: Kind, origin: Point, team: u8) -> World {
    let mut e = domination_tests::fixture_with_drivers(0, team, true, true);
    e.match_started = true;
    e.wire_profile = WireProfileCatalog::embedded()
        .profile_for_protocol(20231, 1740)
        .unwrap();
    e.v212 = Some(dialect());
    let world = &mut e.domination_gameplay.as_mut().unwrap().state;
    let areas = Areas::synthetic_v212_domination([110, 111]);
    world.frag_ground_areas = Some(Arc::new(
        Areas::from_bytes_for(&serde_json::to_vec(&areas).unwrap(), Scope::Domination).unwrap(),
    ));
    world.ground_damage = Arc::new(
        serde_json::from_value(json!({
            "friendly_fire_multiplier":0.5,
            "profiles":[{"vehicle_type_token":110,"faction":0,"max_health":150.,
                "critical_loss_percent_per_second":0.,
                "armor":{"rating":65.,"prevention":1.,"coverage":vec![0.95;4]}}],
            "areas":vec![json!({"armor_area":0,"multiplier":1.});11]
        }))
        .unwrap(),
    );
    seed(&mut e, kind, origin);
    let m = e.deployables.as_mut().unwrap().live.get_mut(&0).unwrap();
    m.rule.blast.vehicle_hp = 1500.;
    m.rule.blast.half_radius_m = 5.;
    m.fired = true;
    e
}

fn board(e: &mut World, seat: u8, owned: u32) -> String {
    let id = add_peer(e, u16::from(seat) + 1, 0, 0);
    let peer = e.peers.get_mut(&id).unwrap();
    peer.allocation_sequence = e.active.as_ref().unwrap().allocation_sequence + u64::from(seat) + 1;
    peer.ground_seat = Some(PassengerSeat {
        vehicle_index: 0,
        seat,
    });
    grant(peer, owned);
    id
}

fn grant(peer: &mut Active, owned: u32) {
    // Invented skill ordinals. Use the same list and bit resolution as admission.
    let row = |name| {
        json!({"MagCharacterSkill":{"Green":{"Available":true},
        "Default":{"Modifiers":[{"Modifier":name,"ModifierValue":-0.1}]}}})
    };
    let skill = row("kCharModVehicleMineResistance");
    let catalog = SkillCatalog::from_value(json!({"schema_version":2,"application_id":20231,
        "table":{"Skills":{"MagCharacterSkill4":skill,"MagCharacterSkill5":skill,
        "MagCharacterSkill6":skill,"MagCharacterSkill7":row("kCharModUnknownSynthetic")}}}))
    .unwrap();
    peer.reservation.character.skills = Some([owned << 4, 0, 0, 0, 0]);
    peer.modifiers = catalog
        .resolve(0, peer.reservation.character.skills.as_ref().unwrap())
        .unwrap();
}

fn check(mut e: World, hp: f64, modifier: Option<f32>) -> Value {
    e.tick_deployables(ms(1400), 1).unwrap();
    let blast = logs(&e)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|r| r["op"] == "deployable_blast")
        .unwrap_or_else(|| panic!("{}", logs(&e)));
    let hit = &blast["ground"][0];
    assert_eq!(hit["vehicle_index"], 0, "{blast}");
    assert!(
        (hit["amount_hp"].as_f64().unwrap() - hp).abs() < 0.0001,
        "{hit} expected {hp}"
    );
    assert_eq!(
        hit.get("vehicle_mine_resistance").cloned(),
        modifier.map(|v| json!(v))
    );
    assert_eq!(
        hit["health_after_quarter_points"],
        e.ground_runtime
            .as_ref()
            .unwrap()
            .get(0)
            .unwrap()
            .health_quarter_points
    );
    hit.clone()
}

const DIRECT: Point = [2., 2., 4.];

#[test]
fn driver_rows_stack_before_armor_and_direct_hits_ignore_falloff() {
    for (bits, hp, modifier) in [
        (0, 71.75, None),
        (8, 71.75, None),
        (1, 64.25, Some(-0.1)),
        (7, 49.25, Some(-0.3)),
    ] {
        let mut e = scene(Kind::Vehicle, DIRECT, 1);
        board(&mut e, 0, bits);
        assert_ne!(check(e, hp, modifier)["location"], 10);
    }
}

#[test]
fn nonimpact_uses_unrounded_falloff_then_resistance_then_friendly_scaling() {
    for (height, scale, hp) in [(2.604, 0.7396, 52.22), (2.6, 0.74, 52.25)] {
        let e = scene(Kind::Vehicle, [2., 2. - height, 2.], 1);
        let hit = check(e, hp, None);
        assert_eq!(hit["location"], 10);
        assert!((hit["radial_scale"].as_f64().unwrap() - scale).abs() < 0.00001);
    }
    let mut e = scene(Kind::Vehicle, [2., -0.6, 2.], 0);
    board(&mut e, 0, 1);
    check(e, 21.725, Some(-0.1));
}

#[test]
fn passengers_never_supply_the_driver_skill() {
    for driver in [false, true] {
        let mut e = scene(Kind::Vehicle, DIRECT, 1);
        board(&mut e, 2, 7);
        if driver {
            board(&mut e, 0, 0);
        }
        check(e, 71.75, None);
    }
}

#[test]
fn a_latched_blast_reads_the_driver_when_processed() {
    for died in [true, false] {
        let mut e = scene(Kind::Vehicle, DIRECT, 1);
        let id = board(&mut e, 0, 7);
        e.tick_mines(ms(1400), 1, 0).unwrap();
        let driver = e.peers.get_mut(&id).unwrap();
        if died {
            driver.life = CharacterLife::AwaitingRespawn { generation: 1 };
        } else {
            driver.ground_seat = None;
        }
        check(e, 71.75, None);
    }
    let mut e = scene(Kind::Vehicle, DIRECT, 1);
    e.tick_mines(ms(1400), 1, 0).unwrap();
    board(&mut e, 0, 1);
    check(e, 64.25, Some(-0.1));
}

#[test]
fn remote_c4_personnel_and_legacy_protocol_skip_resistance() {
    for kind in [Kind::Remote, Kind::Personnel, Kind::Vehicle] {
        let mut e = scene(kind, [2., 2., 0.], 1);
        if kind == Kind::Vehicle {
            e.v212 = None;
            assert_eq!(e.wire_profile.protocol(), 1740);
        }
        board(&mut e, 0, 7);
        check(e, 71.75, None);
    }
}

#[test]
fn resistance_is_bound_to_each_hit_vehicle_and_its_generation() {
    let mut e = scene(Kind::Vehicle, DIRECT, 1);
    board(&mut e, 0, 1);
    let id = state(&e).live[&0].source.projectile_id;
    let key = e.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    let other = e.ground_runtime.as_ref().unwrap().get(1).unwrap().key;
    assert_eq!(e.vehicle_mine_resistance(id, key), -0.1);
    assert_eq!(e.vehicle_mine_resistance(id, other), 0.);
    e.ground_runtime.as_mut().unwrap().reset().unwrap();
    assert_eq!(e.vehicle_mine_resistance(id, key), 0.);
}

#[test]
fn guided_rocket_and_frag_ignore_a_skilled_driver() {
    use crate::{
        projectile::{ProjectileTerminal, ProjectileTerminalReason},
        spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::frag_ground_damage::ground_blast_fixture,
    };
    let mut e = ground_blast_fixture(true);
    e.v212 = Some(dialect());
    let mut position = e.current_ground_vehicle(4).unwrap().position;
    position.z += 2.;
    let origin = point(position);
    seed(&mut e, Kind::Vehicle, origin);
    let mut source = state(&e).live[&0].source.clone();
    source.projectile_id = 0x1380_0000 | u32::from(source.player);
    let driver = e.active.as_mut().unwrap();
    driver.ground_seat = Some(PassengerSeat {
        vehicle_index: 4,
        seat: 0,
    });
    grant(driver, 7);
    assert!(e.ground_driver_authority(e.active.as_ref().unwrap(), 4));
    // Guided terminals use the infantry rocket path. Keep a live mine with
    // the same low index so a lookup by index alone would match.
    let guided = e
        .prepare_infantry_rocket_acquisition_ground(
            &source,
            origin.map(f64::from),
            crate::infantry_rockets::Blast {
                half_radius_m: 4.,
                outer_radius_m: 6.,
                material_penetration: 1.7,
                character_hp: 1.,
                vehicle_hp: 200.,
            },
            ms(3400),
        )
        .unwrap();
    let frag = e
        .prepare_ground_frag(
            e.active.as_ref().unwrap(),
            e.ground_runtime.as_ref().unwrap(),
            None,
            &[ProjectileTerminal {
                item_id: 4,
                slot: 3,
                generation: 1,
                position: Some(position),
                reason: ProjectileTerminalReason::ReportedDetonation,
            }],
            ms(3400),
        )
        .unwrap();
    for (hit, expected) in [(guided, 24.375), (frag, 10.3125)] {
        assert_eq!(hit.audit[0]["amount_hp"], expected);
        assert!(hit.audit[0].get("vehicle_mine_resistance").is_none());
    }
}
