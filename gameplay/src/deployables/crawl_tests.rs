use super::*;
use crate::{
    player_tracking::ClientCharacterFields,
    replication::{CharacterState, multiplayer::CharacterOwnerDelta},
    skill_catalog::SkillCatalog,
};

fn grant(actor: &mut Active, value: f32, owned: bool) {
    // Arbitrary skill ordinal and amounts. The authored name selects the effect.
    let catalog = SkillCatalog::from_value(json!({
        "schema_version":2, "application_id":20231,
        "table":{"Skills":{"MagCharacterSkill36":{"MagCharacterSkill":{
            "Green":{"Available":true},"Black":{"Available":true},"Red":{"Available":true},
            "Default":{"Modifiers":[{"Modifier":"kCharModBypassMinesWhileProne",
                "ModifierValue":value}]}
        }}}}
    }))
    .unwrap();
    actor.modifiers = catalog
        .resolve(
            actor.reservation.character.faction,
            &[0, u32::from(owned) << 4, 0, 0, 0],
        )
        .unwrap();
}

fn report(e: &mut World, sequence: u32, pose: Option<(u8, u8)>, z: f32) {
    let bytes = CharacterOwnerDelta {
        sequence,
        timestamp_ms: 1000 + sequence * 50,
        player: e.active.as_ref().unwrap().reservation.player,
        fields: &ClientCharacterFields {
            state: pose.map(|(state, stance)| CharacterState {
                state,
                stance,
                user_data: [0; 3],
            }),
            position: Some(CharacterPosition { x: 100., y: 3., z }),
            ..Default::default()
        },
    }
    .encode_with_profile(e.wire_profile)
    .unwrap();
    let packet = live_objects::to_v212(&bytes, 1, u32::MAX, &Default::default());
    let crate::protocol_v212::live::Inbound::Forward(update) =
        e.v212.unwrap().inbound(&packet.bytes).unwrap()
    else {
        panic!()
    };
    dispatch(e, &update, 1000 + u64::from(sequence) * 50).unwrap();
}

#[test]
fn owner_prone_persists_across_position_deltas_until_standing_in_the_same_cone() {
    let mut e = planted(4, None);
    let peer = e.peers.remove("synthetic-reservation-0000").unwrap();
    let owner = e.active.replace(peer).unwrap();
    e.peers.insert(owner.reservation.id.clone(), owner);
    grant(e.active.as_mut().unwrap(), 0.01, true);
    report(&mut e, 2, Some((18, 2)), 102.75);
    report(&mut e, 3, None, 102.5);
    report(&mut e, 3, Some((1, 0)), 102.);
    let actor = e.active.as_ref().unwrap();
    assert_eq!(actor.owner_fields.state.unwrap().state, 18);
    assert_eq!(actor.tracking.sample.unwrap().position.z, 102.5);
    e.tick_deployables(ms(1300), 1).unwrap();
    assert!(!state(&e).live[&0].fired);
    assert!(!logs(&e).contains("deployable_trigger"));
    report(&mut e, 7, Some((1, 0)), 102.);
    e.tick_deployables(ms(1600), 1).unwrap();
    assert!(state(&e).live[&0].fired);
    assert!(logs(&e).contains("deployable_trigger"));
}

#[test]
fn only_a_positive_owned_modifier_and_ordinary_prone_bypass_proximity() {
    for (pose, value, owned, detector, bypass) in [
        (Some((18, 2)), 0.25, true, true, true),
        (Some((18, 2)), 0.25, true, false, true),
        (Some((18, 3)), 0.25, true, false, true),
        (Some((18, 2)), 0.25, false, true, false),
        (Some((18, 2)), 0., true, true, false),
        (Some((18, 2)), -0.25, true, true, false),
        (Some((19, 2)), 0.25, true, true, false),
        (Some((1, 2)), 0.25, true, true, false),
        (Some((1, 0)), 0.25, true, true, false),
        (None, 0.25, true, true, false),
    ] {
        let mut e = planted(4, None);
        place_victim(&mut e, [100., 3., 102.]);
        let peer = e.peers.values_mut().next().unwrap();
        peer.spawned_loadout.as_mut().unwrap().inventories[0].slots[5] =
            detector.then_some(DETECTOR);
        peer.owner_fields.state = pose.map(|(state, stance)| CharacterState {
            state,
            stance,
            user_data: [0; 3],
        });
        grant(peer, value, owned);
        e.tick_deployables(ms(1300), 1).unwrap();
        assert_eq!(
            state(&e).live[&0].fired,
            !bypass,
            "{pose:?} {value} {owned} {detector}"
        );
    }
}

#[test]
fn neither_legacy_protocol_nor_pre_revive_state_grants_a_bypass() {
    for legacy in [true, false] {
        let mut e = planted(4, None);
        if legacy {
            e.v212 = None;
        }
        place_victim(&mut e, [100., 3., 102.]);
        let peer = e.peers.values_mut().next().unwrap();
        grant(peer, 0.5, true);
        peer.revive_state_pending = !legacy;
        peer.owner_fields.state = Some(CharacterState {
            state: 18,
            stance: 2,
            user_data: [0; 3],
        });
        e.tick_deployables(ms(1300), 1).unwrap();
        assert!(state(&e).live[&0].fired);
    }
}

#[test]
fn bypass_neither_disarms_the_mine_nor_protects_against_its_blast() {
    let mut e = planted(4, None);
    place_victim(&mut e, [100., 3., 102.]);
    let peer = e.peers.values_mut().next().unwrap();
    grant(peer, 0.5, true);
    peer.owner_fields.state = Some(CharacterState {
        state: 18,
        stance: 2,
        user_data: [0; 3],
    });
    e.tick_deployables(ms(1300), 1).unwrap();
    assert!(!state(&e).live[&0].fired);
    e.deployables
        .as_mut()
        .unwrap()
        .live
        .get_mut(&0)
        .unwrap()
        .fired = true;
    e.tick_deployables(ms(1350), 1).unwrap();
    assert!(victim(&e).last_damage.health_quarter_points < 400);
}
