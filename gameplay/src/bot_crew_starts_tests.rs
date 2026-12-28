//! SYNTHETIC first placements of a match: one bot for each bunker gun starts
//! beside it. Everything here goes through the tick that places the bots.
use super::*;
use crate::{bot_seats::tests::floors, protocol_v212::live::LiveConfig, replication::BitReader};

/// [`staffed`]'s world before its bots are placed: `bots` are only the places
/// they normally start at. The other side has its own, far from the guns. The
/// player is on foot, in squad 16.
fn opening(game_type: u8, bots: &[(u16, f32, f32)]) -> World {
    let mut engine = staffed(game_type, bots);
    let items = bot_registry::identity_tests::bootstrap_items()
        .with_retail_combat(bot_teammate_healing_tests::medic_combat());
    engine.item_catalog = std::sync::Arc::new(items);
    let registry = &mut engine.bot_registry;
    registry.bots.clear();
    let slots = &mut registry.config.as_mut().unwrap().slots;
    let mut place = slots[0].clone();
    (place.team, place.squad) = (0, None);
    for i in 0..=bots.len() as u8 {
        let (x, z) = (58. - 1.5 * f32::from(i % 8), 1.5 + 1.5 * f32::from(i / 8));
        place.position = position([x, 0., z]);
        slots.push(place.clone());
    }
    registry.set_total_for_test(2 * (bots.len() + 1));
    engine
}

/// Seven places to start at for three squads, one of them with the player: as
/// many as this world has room for.
const PLACES: [(u16, f32, f32); 7] = [
    (16, 4., 50.),
    (16, 6., 50.),
    (17, 4., 53.),
    (17, 6., 53.),
    (17, 8., 53.),
    (18, 4., 56.),
    (18, 6., 56.),
];

/// Select `crews` and `starts`, as the two settings do.
fn set(engine: &mut World, crews: Option<&str>, starts: Option<&str>) {
    let config = LiveConfig::default()
        .with_vehicles(Some("emplacement,turret"), None, None)
        .unwrap()
        .with_bot_crews(crews)
        .unwrap()
        .with_bot_crew_starts(starts)
        .unwrap();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config,
    ));
}

/// The first bots were placed with these starts switched off. They are still to
/// come from here on.
fn switch_on(engine: &mut World) {
    set(engine, Some("turrets"), None);
    engine.bot_registry.first_starts = Default::default();
}

/// The first tick of the bots, which places them all.
fn place_all(engine: &mut World) {
    engine.active.as_mut().unwrap().last_event = at(1000);
    engine.tick_bots(at(1000), 1).unwrap();
}

/// (gun, bot) of every bot that started beside one.
fn starters(engine: &World) -> Vec<(u16, u16)> {
    let rows = crew_rows(engine, "bot_crew_start");
    rows.into_iter().map(|(gun, bot, _)| (gun, bot)).collect()
}

/// (gun, why nobody started there).
fn unstaffed(engine: &World) -> Vec<(u16, String)> {
    records(engine, "bot_crew_no_start")
        .iter()
        .map(|row| {
            (
                row["bunker_index"].as_u64().unwrap() as u16,
                row["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn feet(engine: &World, bot: u16) -> replication::CharacterPosition {
    engine.bot_registry.bots[&bot]
        .target
        .runtime
        .unwrap()
        .position
}

/// Where `bot` normally starts.
fn normal_place(engine: &World, bot: u16) -> replication::CharacterPosition {
    let registry = &engine.bot_registry;
    registry.config.as_ref().unwrap().slots[registry.bots[&bot].slot].position
}

fn away(a: replication::CharacterPosition, b: replication::CharacterPosition) -> f64 {
    distance(point(a), point(b))
}

/// The state and position with which a character creation `wire` shows `bot`.
fn shown(engine: &World, bot: u16, wire: &[u8]) -> Option<(u8, replication::CharacterPosition)> {
    let profile = engine.wire_profile;
    let update = replication::ObjectUpdate::decode_with_profile(wire, profile).ok()?;
    if update.header.object_type_mask & (1 << 3) == 0 {
        return None;
    }
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    if bits.read(1) != Ok(1) || bits.read(16) != Ok(u32::from(bot)) || bits.read(2) != Ok(3) {
        return None;
    }
    assert_eq!(bits.read(1), Ok(1)); // Owner.
    bits.read(16).unwrap();
    assert_eq!(bits.read(2), Ok(1)); // CharacterInfo.
    bits.position += profile.team_bits() + 16;
    let name = bits.read(16).unwrap() as usize;
    bits.position += 8 * name + 16 + 16 + 32 + 36 * 8;
    assert_eq!(bits.read(1), Ok(1)); // State.
    let state = bits.read(8).unwrap() as u8 & 63;
    bits.read(24).unwrap();
    assert_eq!(bits.read(1), Ok(1)); // Position.
    let x = bits.read(16).unwrap() as f32 / 32.;
    let down = bits.read(1).unwrap() == 1;
    let y = bits.read(16).unwrap() as f32 / 32.;
    let z = bits.read(16).unwrap() as f32 / 32.;
    Some((state, position([x, if down { -y } else { y }, z])))
}

#[test]
fn each_gun_has_a_bot_beside_it_from_the_first_tick_and_manned_a_moment_later() {
    for game_type in [1, 2] {
        // The second gun is too high to reach from the ground.
        let mut engine = opening(game_type, &PLACES);
        place_hospital(&mut engine, 6, [40., 9., 40.]);
        place_exit(&mut engine, 6, [40., 0., 40.]);
        place_all(&mut engine);
        let started = starters(&engine);
        assert_eq!(started.iter().map(|gun| gun.0).collect::<Vec<_>>(), [5, 6]);
        for &(gun, bot) in &started {
            let exit = position(if gun == 5 {
                [22., 0., 20.]
            } else {
                [42., 0., 40.]
            });
            let here = feet(&engine, bot);
            assert!(away(here, exit) < 0.1, "{here:?}");
            let held = &engine.bot_registry.bots[&bot];
            assert!(held.seat.is_none() && held.crew_walk && held.health == 400);
            assert_eq!(walker(&engine, gun), Some(bot));
            // A client meets it there, on foot. Nothing it is sent shows it
            // anywhere else.
            let sent = &engine.active.as_ref().unwrap().pending_shared;
            let shown: Vec<_> = sent
                .iter()
                .filter_map(|wire| shown(&engine, bot, wire))
                .collect();
            let [(1, at)] = shown[..] else {
                panic!("one creation: {shown:?}")
            };
            assert!(away(at, exit) < 0.1, "{at:?}");
            let row = &records(&engine, "bot_crew_start")[usize::from(gun - 5)];
            assert_eq!(row["exit"], json!(exit));
            assert_eq!(row["generation"], bot_life(&engine, bot));
            assert_eq!(row["squad_index"], squad(&engine, bot));
            let hospital = engine.bunker_world.as_ref().unwrap().hospital(gun);
            let gun_m = f64::from(hospital.unwrap().mount_distance(here));
            assert!(
                (row["gun_m"].as_f64().unwrap() - gun_m).abs() < 0.01,
                "{row}"
            );
        }
        let summary = records(&engine, "bot_crew_starts");
        assert_eq!(summary.len(), 1);
        assert_eq!(
            (
                &summary[0]["guns"],
                &summary[0]["placed"],
                &summary[0]["not_placed"]
            ),
            (&json!(2), &json!(2), &json!({}))
        );
        // They take the guns by the rules for every other bot.
        let done = run(&mut engine, 1050, 1500, |engine| {
            gunner(engine, 5).is_some() && gunner(engine, 6).is_some()
        });
        assert!(done.is_some(), "{:?}", engine.bot_crews.posts);
        for (gun, bot) in started {
            assert_eq!(gunner(&engine, gun), Some(bot));
        }
        assert_eq!(crew_rows(&engine, "bot_crew_boarded").len(), 2);
        assert!(records(&engine, "bot_crew_assigned").is_empty());
        // And stay there.
        run(&mut engine, 1550, 8000, |_| false);
        assert!(crew_rows(&engine, "bot_crew_released").is_empty());
    }
}

#[test]
fn every_other_bot_starts_exactly_as_it_would_have() {
    let placed = |starts| {
        let mut engine = opening(2, &PLACES);
        set(&mut engine, Some("turrets"), starts);
        place_all(&mut engine);
        engine
    };
    let (on, off) = (placed(None), placed(Some("0")));
    let moved: Vec<_> = starters(&on).into_iter().map(|gun| gun.1).collect();
    assert_eq!(moved.len(), 2);
    assert_eq!(on.bot_registry.bots.len(), 15);
    for (id, bot) in &on.bot_registry.bots {
        let normal = &off.bot_registry.bots[id];
        let looks = |bot: &WorldBot| {
            let Some(runtime) = bot.target.runtime else {
                panic!("alive")
            };
            let of = &bot.target;
            (
                (bot.slot, bot.role_slot, bot.life_spawn, runtime.generation),
                (
                    of.squad,
                    of.display_name.clone(),
                    format!("{:?}", of.loadout),
                ),
            )
        };
        assert_eq!(looks(bot), looks(normal), "bot {id}");
        assert_eq!(feet(&off, *id), normal_place(&off, *id));
        assert_eq!(
            feet(&on, *id) == normal_place(&on, *id),
            !moved.contains(id)
        );
    }
    // The records of the placement are the same, bot for bot.
    let spawned = |engine: &World| records(engine, "bot_population_spawn");
    assert_eq!(spawned(&on), spawned(&off));
}

#[test]
fn the_setting_turns_off_only_this_and_does_nothing_without_crews() {
    let played = |crews, starts| {
        let mut engine = opening(2, &PLACES);
        set(&mut engine, crews, starts);
        place_all(&mut engine);
        run(&mut engine, 1050, 20_000, |_| false);
        engine
    };
    // Without it a bot is sent, as before.
    let off = played(Some("turrets"), Some("0"));
    let log = untimed(&off.writer);
    assert!(!log.contains("bot_crew_start") && !log.contains("bot_crew_no_start"));
    let sent = records(&off, "bot_crew_assigned");
    assert_eq!(sent[0]["timestamp_ms"], 1300, "once they are on the ground");
    assert!(sent[0]["route_m"].as_f64().unwrap() > 20.);
    // Without crews no record and no bot knows of it.
    let none = untimed(&played(None, Some("0")).writer);
    assert!(!none.contains("bot_crew") && !none.contains("bot_seat"));
    assert_eq!(untimed(&played(None, None).writer), none);
}

#[test]
fn only_the_first_lives_of_a_match_start_at_a_gun() {
    let mut engine = opening(2, &PLACES);
    place_all(&mut engine);
    let manned = |engine: &World| gunner(engine, 5).and(gunner(engine, 6)).is_some();
    let now = run(&mut engine, 1050, 1500, manned).unwrap();
    let [(_, first), (_, second)] = starters(&engine)[..] else {
        panic!("two")
    };
    // One dies: its next life starts where its first one would have.
    let life = bot_life(&engine, first);
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    engine.apply_bot_damage(first, life, dead, at(now)).unwrap();
    let again = run(&mut engine, now + 50, now + 60_000, |engine| {
        engine.bot_registry.bots[&first].health > 0
    });
    let again = again.expect("another life");
    assert_ne!(bot_life(&engine, first), life);
    assert_eq!(records(&engine, "bot_respawn").len(), 1);
    let place: replication::CharacterPosition =
        serde_json::from_value(records(&engine, "bot_respawn")[0]["position"].clone()).unwrap();
    assert_eq!(place, normal_place(&engine, first));
    // One is replaced by a player who leaves again: its successor is no
    // different.
    engine.retire_bot_for_human(second, at(again), 1).unwrap();
    destroy(&mut engine, 6);
    run(&mut engine, again + 50, again + 1000, |_| false);
    assert_eq!(engine.bot_registry.bots.len(), 15);
    let spawned = records(&engine, "bot_population_spawn");
    assert_eq!(spawned.len(), 16);
    // Nor is a bunker rebuilt.
    rebuild_hospital(&mut engine, 6);
    run(&mut engine, again + 1050, again + 1500, |_| false);
    assert_eq!(starters(&engine).len(), 2);
    assert_eq!(records(&engine, "bot_crew_starts").len(), 1);
}

#[test]
fn a_bot_that_takes_a_players_place_late_starts_normally() {
    // Two on a side, and both defenders are players: no bot defends.
    let mut engine = opening(2, &[(17, 4., 53.)]);
    let other = join(&mut engine, OTHERS);
    place_all(&mut engine);
    run(&mut engine, 1050, 10_000, |_| false);
    let defends = |bot: &WorldBot| bot.target.squad.team() == 1;
    assert!(!engine.bot_registry.bots.values().any(defends));
    engine.peers.remove(&other).unwrap();
    run(&mut engine, 600_000, 600_500, |_| false);
    let (&bot, _) = engine
        .bot_registry
        .bots
        .iter()
        .find(|(_, bot)| defends(bot))
        .expect("a replacement");
    assert_eq!(starters(&engine), []);
    assert!(away(feet(&engine, bot), normal_place(&engine, bot)) < 4.);
    assert_eq!(records(&engine, "bot_crew_starts").len(), 1);
    // The guns had their chance when the side came in.
    let none = [5, 6].map(|gun| (gun, "no_bot".to_owned()));
    assert_eq!(unstaffed(&engine), none);
    // It is sent on foot, as to any open gun.
    assert_eq!(records(&engine, "bot_crew_assigned").len(), 1);
}

/// Leave the attackers `places` to start at; the rest are given back by the
/// returned slots.
fn block_attackers(engine: &mut World, places: usize) -> Vec<bot_registry::BotSlot> {
    let slots = &mut engine.bot_registry.config.as_mut().unwrap().slots;
    let all = slots.clone();
    let mut kept = 0;
    slots.retain(|slot| {
        kept += usize::from(slot.team == 0);
        slot.team == 1 || kept <= places
    });
    all
}

#[test]
fn a_gun_gets_its_starter_when_the_first_bots_come_in_over_several_ticks() {
    // Attackers without room to start hold up everybody after the first
    // defender.
    let blocked = |until: u64| {
        let mut engine = opening(2, &PLACES);
        let all = block_attackers(&mut engine, 2);
        place_all(&mut engine);
        let first = starters(&engine);
        assert_eq!(engine.bot_registry.bots.len(), 3);
        assert_eq!(first.len(), 1);
        run(&mut engine, 1050, until, |_| false);
        // Nothing is said of the other gun before it is settled.
        let settled = until >= 6000;
        assert_eq!(unstaffed(&engine).is_empty(), !settled);
        assert_eq!(
            records(&engine, "bot_crew_starts").len(),
            usize::from(settled)
        );
        engine.bot_registry.config.as_mut().unwrap().slots = all;
        run(&mut engine, until + 50, until + 50, |_| false);
        assert_eq!(engine.bot_registry.bots.len(), 15);
        engine
    };
    let engine = blocked(5000);
    let [(5, _), (6, second)] = starters(&engine)[..] else {
        panic!("{:?}", starters(&engine))
    };
    assert!(away(feet(&engine, second), position([42., 0., 40.])) < 0.1);
    // One of those that have just come in: nobody saw it anywhere else.
    let shown_at = records(&engine, "bot_crew_start")[1]["timestamp_ms"].clone();
    assert_eq!(shown_at, 5050);
    let came_in = records(&engine, "bot_population_spawn");
    let place = |bot| came_in.iter().position(|row| row["object_index"] == bot);
    assert!(place(second) >= Some(3));
    let summary = &records(&engine, "bot_crew_starts")[..];
    assert_eq!(summary.len(), 1);
    assert_eq!(
        (&summary[0]["guns"], &summary[0]["placed"]),
        (&json!(2), &json!(2))
    );
    // Five seconds after the first it is over.
    let engine = blocked(6000);
    assert_eq!(starters(&engine).len(), 1);
    assert_eq!(unstaffed(&engine), [(6, "no_bot".to_owned())]);
    assert_eq!(
        records(&engine, "bot_crew_no_start")[0]["timestamp_ms"],
        6000
    );
    assert_eq!(records(&engine, "bot_crew_starts").len(), 1);
}

#[test]
fn a_bot_that_came_in_earlier_is_not_moved() {
    // The second is by far the nearest to gun 6, where the player is in the way.
    let mut engine = opening(
        2,
        &[
            (17, 4., 53.),
            (17, 30., 44.),
            (17, 6., 53.),
            (17, 8., 53.),
            (17, 10., 53.),
        ],
    );
    walk_to(&mut engine, [42., 0., 40.]);
    let all = block_attackers(&mut engine, 3);
    place_all(&mut engine);
    let seen: Vec<_> = engine.bot_registry.bots.keys().copied().collect();
    assert_eq!(seen.len(), 5);
    assert_eq!(starters(&engine).len(), 1);
    // He leaves, and the others come in.
    walk_to(&mut engine, [55., 0., 5.]);
    engine.bot_registry.config.as_mut().unwrap().slots = all;
    run(&mut engine, 1050, 1050, |_| false);
    let [_, (6, bot)] = starters(&engine)[..] else {
        panic!("{:?}", unstaffed(&engine))
    };
    assert!(!seen.contains(&bot));
}

#[test]
fn another_map_starts_at_its_own_guns() {
    use match_profiles::static_world::tests::{ARMED, arena_registry};
    let mut engine = opening(2, &PLACES);
    place_all(&mut engine);
    run(&mut engine, 1050, 3000, |_| false);
    assert_eq!(starters(&engine).len(), 2);
    // Its bunkers stand elsewhere.
    let mut next = opening(2, &PLACES);
    for (gun, x) in [(5, 14.), (6, 30.)] {
        place_hospital(&mut next, gun, [x, 1.5, 34.]);
        place_exit(&mut next, gun, [x, 0., 34.]);
    }
    let maps = arena_registry(0.5, None).with_world_for_test(ARMED, &next, 16);
    engine.match_profiles = Some(maps);
    // Only the selection resets the world. The player comes back after it.
    let player = engine.active.take().unwrap();
    engine
        .select_match_profile("synthetic-next".into(), ARMED.into(), 1)
        .unwrap();
    engine.active = Some(player);
    // The arena has no mode data, from which a map's guns have their muzzles.
    assert!(engine.hospital_rockets.is_none());
    engine.hospital_rockets = next.hospital_rockets;
    assert!(engine.bot_registry.bots.is_empty());
    run(&mut engine, 90_000, 90_050, |_| false);
    let rows = records(&engine, "bot_crew_start");
    assert_eq!(rows.len(), 4);
    for (row, x) in rows[2..].iter().zip([16., 32.]) {
        assert_eq!(row["exit"], json!(position([x, 0., 34.])));
        assert_eq!(row["timestamp_ms"], 90_000);
        let gun = row["bunker_index"].as_u64().unwrap() as u16;
        assert_eq!(
            gunner(&engine, gun).map(u64::from),
            row["object_index"].as_u64()
        );
    }
}

#[test]
fn a_client_may_meet_a_starter_only_once_it_has_boarded() {
    // 31 bots: a client is given 16 of them first, those who came in last.
    let mut places: Vec<_> = PLACES.to_vec();
    let far = |i: u8| (1.5 + 1.3 * f32::from(i % 4), 57.3 + 1.3 * f32::from(i / 4));
    places.extend((0..8).map(far).map(|(x, z)| (19, x, z)));
    let mut engine = opening(2, &places);
    let catalog = engine.spawn_catalog.as_mut().unwrap();
    catalog.set_team_capacity_for_test(16);
    place_all(&mut engine);
    assert_eq!(engine.bot_registry.bots.len(), 31);
    let started = starters(&engine);
    assert_eq!(started.len(), 2);
    let mut met = std::collections::BTreeMap::new();
    for ms in (1050..=1500).step_by(50) {
        let me = engine.active.as_mut().unwrap();
        let sent = std::mem::take(&mut me.pending_shared);
        me.shared_frames_drained += sent.len() as u64;
        for wire in &sent {
            for &(gun, bot) in &started {
                if let Some((state, _)) = shown(&engine, bot, wire) {
                    let boarded = gunner(&engine, gun) == Some(bot);
                    assert!(met.insert(bot, (state, boarded)).is_none(), "met twice");
                } else if let Some(update) = decode(wire, engine.wire_profile) {
                    // Of a bot it has not met it is told nothing.
                    let known = met.contains_key(&bot);
                    assert!(update.character != bot || known, "{update:?}");
                }
            }
        }
        engine.active.as_mut().unwrap().last_event = at(ms);
        engine.tick_bot_crews(at(ms), 1).unwrap();
        engine.tick_bots(at(ms), 1).unwrap();
    }
    // One is among the first 16, and is met on foot. The other is met later,
    // in its seat.
    let mut met: Vec<_> = met.into_values().collect();
    met.sort_unstable();
    assert_eq!(met, [(1, false), (14, true)]);
}

#[test]
fn a_new_match_starts_at_the_guns_again() {
    let mut engine = opening(1, &PLACES);
    place_all(&mut engine);
    run(&mut engine, 1050, 3000, |_| false);
    assert_eq!(starters(&engine).len(), 2);
    // As every way to a new match does it.
    engine.reset_objective_world();
    engine.clear_bot_world();
    assert_eq!(engine.bot_crews, Crews::default());
    let done = run(&mut engine, 60_000, 61_000, |engine| {
        engine.bot_crews.built && gunner(engine, 5).is_some() && gunner(engine, 6).is_some()
    });
    assert!(done.is_some());
    assert_eq!(starters(&engine).len(), 4);
    assert_eq!(records(&engine, "bot_crew_starts").len(), 2);
}

#[test]
fn a_world_that_only_empties_fills_up_as_before() {
    let mut engine = opening(1, &PLACES);
    place_all(&mut engine);
    run(&mut engine, 1050, 3000, |_| false);
    // Those at the guns are removed, and the others stay.
    engine.reset_objective_world();
    assert_eq!(engine.bot_registry.bots.len(), 13);
    run(&mut engine, 3050, 3050, |_| false);
    assert_eq!(engine.bot_registry.bots.len(), 15);
    assert_eq!(starters(&engine).len(), 2);
}

/// The bots of `squad` in the order of their indices.
fn members(engine: &World, squad: u16) -> Vec<u16> {
    engine.bot_registry.members(squad).collect()
}

#[test]
fn squads_with_nobody_at_a_gun_go_first_then_those_without_a_player() {
    // Squad 16 has the player, and the nearest bots.
    let squads = |bots: &[(u16, f32, f32)]| -> Vec<u16> {
        let mut engine = opening(2, bots);
        place_all(&mut engine);
        let rows = starters(&engine);
        rows.iter().map(|&(_, bot)| squad(&engine, bot)).collect()
    };
    let near = [(16, 24., 24.), (16, 26., 26.)];
    let two = [(17, 4., 53.), (17, 6., 53.), (17, 8., 53.)];
    let three = [(18, 4., 56.), (18, 6., 56.)];
    let mut both = squads(&[&near[..], &two, &three].concat());
    both.sort_unstable();
    assert_eq!(both, [17, 18]);
    // Rather one from the player's squad than a second from another.
    assert_eq!(squads(&[&near[..], &two].concat()), [17, 16]);
    // With one squad it gives both.
    assert_eq!(squads(&near), [16, 16]);
}

#[test]
fn a_squads_leader_stays_with_it_while_anybody_else_can_go() {
    // Without elections the first member leads: in 17 and 18 a bot.
    let bots = [(17, 24., 24.), (17, 4., 53.), (17, 6., 53.), (18, 38., 44.)];
    let mut engine = opening(2, &bots);
    place_all(&mut engine);
    let leaders = [17, 18].map(|squad| {
        let leader = engine.squad_leader_index(squad, &engine.squad_members(squad, None));
        assert_eq!(leader, members(&engine, squad)[0]);
        leader
    });
    let went: Vec<_> = starters(&engine).iter().map(|gun| gun.1).collect();
    assert_eq!(went.len(), 2);
    assert!(went.iter().all(|bot| !leaders.contains(bot)), "{went:?}");
    assert!(went.iter().all(|&bot| squad(&engine, bot) == 17));
    // Alone in their squads, leaders go.
    let mut engine = opening(2, &[(17, 24., 24.), (18, 38., 44.)]);
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 2);
}

#[test]
fn a_medic_goes_only_when_nobody_else_can() {
    // The nearest bot, which is not the leader, has a medkit.
    let went = |medics: &[usize]| {
        let mut engine = opening(2, &[(17, 4., 53.), (17, 24., 24.), (17, 6., 53.)]);
        destroy(&mut engine, 6);
        set(&mut engine, Some("turrets"), Some("0"));
        place_all(&mut engine);
        for bot in engine.bot_registry.bots.values_mut() {
            let kit = bot.target.loadout.clone();
            if bot.target.squad.team() == 1 && medics.contains(&bot.slot) {
                bot.target.loadout =
                    bot_teammate_healing_tests::with_item(kit, bot_teammate_healing_tests::MEDKIT);
            }
        }
        switch_on(&mut engine);
        let all = engine.bot_registry.bots.keys().copied().collect();
        engine
            .start_first_bots(1, &all, true, &mut Default::default(), at(1000), 1)
            .unwrap();
        engine.bot_registry.bots[&starters(&engine)[0].1].slot
    };
    assert_eq!(went(&[]), 1);
    assert_eq!(went(&[1]), 0);
    assert_eq!(went(&[0, 1, 2]), 1);
}

#[test]
fn a_squad_on_its_leaders_order_gives_nobody() {
    let mut engine = opening(2, &PLACES);
    let ordered = &mut engine.bot_registry.director.squad_orders.ordered;
    ordered.insert(17);
    place_all(&mut engine);
    let went = starters(&engine);
    let mut went: Vec<_> = went.iter().map(|gun| squad(&engine, gun.1)).collect();
    went.sort_unstable();
    assert_eq!(went, [16, 18]);
}

#[test]
fn with_fewer_bots_than_guns_the_rest_say_so() {
    let mut engine = opening(2, &[(17, 4., 53.)]);
    place_all(&mut engine);
    assert_eq!(starters(&engine).len(), 1);
    assert_eq!(starters(&engine)[0].0, 5);
    assert_eq!(unstaffed(&engine), [(6, "no_bot".to_owned())]);
    let summary = &records(&engine, "bot_crew_starts")[0];
    assert_eq!(
        (&summary["guns"], &summary["placed"], &summary["not_placed"]),
        (&json!(2), &json!(1), &json!({"no_bot":1}))
    );
}

#[test]
fn the_choice_is_the_same_every_time() {
    let choice = || {
        let mut engine = opening(2, &PLACES);
        place_all(&mut engine);
        starters(&engine)
    };
    assert_eq!(choice().len(), 2);
    assert_eq!(choice(), choice());
}

#[test]
fn a_gun_with_no_place_beside_it_gets_a_bot_on_foot() {
    type Change = fn(&mut World);
    // Whether one can still walk there.
    let cases: [(&str, &str, bool, Change); 6] = [
        ("nothing to stand on", "no_ground", false, |engine| {
            place_exits(engine, 5, &[[2., 4., 0.]]);
        }),
        // Between two surfaces nobody can stand between.
        ("inside a wall", "no_ground", true, |engine| {
            obstruct(engine, &[[21., 19., 23., 21.]]);
        }),
        // It would stand 1.9 m under the raised floor the exit is on, right
        // below it, and the gun is out of reach from there.
        ("under a raised floor", "out_of_reach", false, |engine| {
            place_hospital(engine, 5, [20., 9., 20.]);
            place_exit(engine, 5, [20., 1.9, 20.]);
        }),
        ("somebody stands there", "occupied", true, |engine| {
            walk_to(engine, [22., 0., 20.]);
        }),
        ("closed", "exits_closed", false, |engine| {
            engine.build_posts();
            let post = &mut engine.bot_crews.posts[0];
            assert_eq!(post.seat, GUN);
            post.closed.push(position([22., 0., 20.]));
        }),
        ("a wreck", "gun_unavailable", false, wreck),
    ];
    for (what, reason, on_foot, change) in cases {
        let mut engine = opening(2, &PLACES);
        change(&mut engine);
        place_all(&mut engine);
        assert_eq!(unstaffed(&engine), [(5, reason.to_owned())], "{what}");
        let started = starters(&engine);
        assert_eq!(started.len(), 1, "{what}");
        assert_eq!(started[0].0, 6);
        let summary = &records(&engine, "bot_crew_starts")[0];
        assert_eq!(summary["not_placed"], json!({reason:1}), "{what}");
        // Everybody else is where they normally start.
        for &bot in engine.bot_registry.bots.keys() {
            let there = feet(&engine, bot) == normal_place(&engine, bot);
            assert_eq!(there, bot != started[0].1, "{what}, bot {bot}");
        }
        if on_foot {
            // One is sent, as to any open gun.
            run(&mut engine, 1050, 1300, |_| false);
            assert!(walker(&engine, 5).is_some(), "{what}");
            let sent = records(&engine, "bot_crew_assigned");
            assert_eq!(sent.len(), 1);
            assert!(sent[0]["route_m"].as_f64().unwrap() > 20.);
        }
    }
    // Of several exits it takes one that is left.
    let mut engine = opening(2, &PLACES);
    place_exits(&mut engine, 5, &[[2., 0., 0.], [0., 0., -2.]]);
    obstruct(&mut engine, &[[21., 19., 23., 21.]]);
    place_all(&mut engine);
    let exit = &records(&engine, "bot_crew_start")[0]["exit"];
    assert_eq!(exit, &json!(position([20., 0., 18.])));
}

#[test]
fn a_bot_starts_on_the_raised_floor_an_exit_lies_under() {
    for height in [0.4, 0.7] {
        // Boarding needs the place itself: the gun is 9 m up.
        let mut engine = opening(2, &PLACES);
        place_hospital(&mut engine, 5, [20., 9., 20.]);
        place_exit(&mut engine, 5, [20., 0., 20.]);
        engine.collision_world = Some(floors(engine.map_name(), &[([14., 14., 26., 26.], height)]));
        place_all(&mut engine);
        let (gun, bot) = starters(&engine)[0];
        assert_eq!(gun, 5);
        let above = f64::from(feet(&engine, bot).y) - height;
        assert!((0.0..0.1).contains(&above), "{above} m above the floor");
        run(&mut engine, 1050, 1050, |_| false);
        assert_eq!(gunner(&engine, 5), Some(bot));
    }
}

#[test]
fn a_bot_whose_life_starts_beside_the_gun_is_its_starter() {
    // Bunkers are start points too. The first member of 17 is not its leader.
    let mut engine = opening(2, &[(17, 22., 20.), (17, 4., 53.), (17, 6., 53.)]);
    destroy(&mut engine, 6);
    place_all(&mut engine);
    let [(5, bot)] = starters(&engine)[..] else {
        panic!("{:?}", unstaffed(&engine))
    };
    assert_eq!(engine.bot_registry.bots[&bot].slot, 0);
    // It stays where it is, and nobody else moves.
    for &bot in engine.bot_registry.bots.keys() {
        assert_eq!(feet(&engine, bot), normal_place(&engine, bot));
    }
    run(&mut engine, 1050, 1050, |_| false);
    assert_eq!(gunner(&engine, 5), Some(bot));
    // Its leader there goes only if nobody else has room.
    let went = |exits: &[[f32; 3]]| {
        let mut engine = opening(2, &[(17, 4., 53.), (17, 6., 53.), (17, 22., 20.)]);
        destroy(&mut engine, 6);
        place_exits(&mut engine, 5, exits);
        place_all(&mut engine);
        let [(5, bot)] = starters(&engine)[..] else {
            panic!("{:?}", unstaffed(&engine))
        };
        engine.bot_registry.bots[&bot].slot
    };
    assert_eq!(went(&[[2., 0., 0.]]), 2);
    assert_ne!(went(&[[2., 0., 0.], [0., 0., -2.]]), 2);
}

#[test]
fn with_every_gun_blocked_everybody_starts_normally() {
    let mut engine = opening(2, &PLACES);
    obstruct(&mut engine, &[[21., 19., 23., 21.], [41., 39., 43., 41.]]);
    place_all(&mut engine);
    assert!(starters(&engine).is_empty());
    let said = unstaffed(&engine);
    assert_eq!(said, [5, 6].map(|gun| (gun, "no_ground".to_owned())));
    for &bot in engine.bot_registry.bots.keys() {
        assert_eq!(feet(&engine, bot), normal_place(&engine, bot));
        assert!(!engine.bot_registry.bots[&bot].on_crew_duty());
    }
}

#[test]
fn nobody_starts_where_a_player_is_aboard() {
    for seat in [0, 12] {
        let mut engine = opening(2, &PLACES);
        // Bots come once somebody is on foot.
        join(&mut engine, OTHERS);
        board(&mut engine, 5, seat, 900);
        assert_eq!(player_seat(&engine), Some((5, seat as u8)));
        place_all(&mut engine);
        assert_eq!(unstaffed(&engine), [(5, "player_aboard".to_owned())]);
        run(&mut engine, 1050, 5000, |_| false);
        assert_eq!((walker(&engine, 5), gunner(&engine, 5)), (None, None));
        assert!(gunner(&engine, 6).is_some());
    }
}

#[test]
fn a_player_at_the_bunker_comes_first() {
    // On foot beside it: the bot waits its ten seconds.
    let mut engine = opening(2, &PLACES);
    walk_to(&mut engine, [20., 0., 23.]);
    place_all(&mut engine);
    let bot = starters(&engine)[0].1;
    let done = run(&mut engine, 1050, 20_000, |engine| {
        gunner(engine, 5).is_some()
    });
    assert_eq!(done, Some(11_050));
    assert_eq!(gunner(&engine, 5), Some(bot));
    // Boarding before it does: the bot goes back to its other work.
    let mut engine = opening(2, &PLACES);
    place_all(&mut engine);
    let bot = starters(&engine)[0].1;
    board(&mut engine, 5, 12, 1010);
    run(&mut engine, 1050, 1050, |_| false);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, bot, "player_aboard".to_owned())]
    );
    assert!(at_work(&engine, bot));
    run(&mut engine, 1100, 10_000, |_| false);
    assert_eq!((walker(&engine, 5), gunner(&engine, 5)), (None, None));
}

/// Not a bot of either side is there.
fn deserted(engine: &World) -> bool {
    engine.bot_registry.bots.is_empty() && records(engine, "bot_population_spawn").is_empty()
}

#[test]
fn bots_come_in_only_once_the_match_has_started() {
    let mut engine = opening(2, &PLACES);
    engine.match_started = false;
    run(&mut engine, 1000, 60_000, |_| false);
    assert!(deserted(&engine));
    engine.match_started = true;
    run(&mut engine, 60_050, 60_050, |_| false);
    assert_eq!(engine.bot_registry.bots.len(), 15);
    assert_eq!(starters(&engine).len(), 2);
    // Without starts nobody waits.
    let mut engine = opening(2, &PLACES);
    set(&mut engine, Some("turrets"), Some("0"));
    engine.match_started = false;
    place_all(&mut engine);
    assert_eq!(engine.bot_registry.bots.len(), 15);
}

#[test]
fn bots_come_in_only_once_the_bunkers_stand() {
    // A mode puts its structures up in its first tick.
    let mut engine = opening(1, &PLACES);
    let mut mode = crate::acquisition_structural::connected_tests::fixture()
        .acquisition_gameplay
        .take();
    crate::acquisition_gameplay_engine::test_support::unstart(mode.as_mut().unwrap());
    engine.acquisition_gameplay = mode;
    place_all(&mut engine);
    assert!(deserted(&engine));
    engine.acquisition_gameplay = None;
    run(&mut engine, 1050, 1050, |_| false);
    assert_eq!(starters(&engine).len(), 2);

    let mut engine = opening(2, &PLACES);
    let mut mode = crate::domination_gameplay_engine::tests::structural_repair::repair_fixture()
        .domination_gameplay
        .take();
    mode.as_mut().unwrap().reset();
    engine.domination_gameplay = mode;
    place_all(&mut engine);
    assert!(deserted(&engine));
    engine.domination_gameplay = None;
    run(&mut engine, 1050, 1050, |_| false);
    assert_eq!(starters(&engine).len(), 2);
}

#[test]
fn a_side_whose_first_bots_wait_says_so_once_and_when_it_is_over() {
    let waits = |engine: &World| -> Vec<_> {
        records(engine, "bot_crew_starts_waiting")
            .iter()
            .map(|row| {
                let ms = row["timestamp_ms"].as_u64().unwrap();
                (ms, row["team"].clone(), row["reason"].clone())
            })
            .collect()
    };
    let ends = |engine: &World| -> Vec<_> {
        records(engine, "bot_crew_starts_ready")
            .iter()
            .map(|row| {
                let ms = row["timestamp_ms"].as_u64().unwrap();
                (ms, row["team"].clone(), row["waited_ms"].clone())
            })
            .collect()
    };
    let mut engine = opening(2, &PLACES);
    engine.match_started = false;
    run(&mut engine, 1000, 3000, |_| false);
    let why = json!("match_not_started");
    let both = [(1000, json!(0), why.clone()), (1000, json!(1), why)];
    assert_eq!(waits(&engine), both);
    assert!(ends(&engine).is_empty());
    engine.match_started = true;
    run(&mut engine, 3050, 4000, |_| false);
    assert_eq!(waits(&engine), both);
    let over = [(3050, json!(0), json!(2050)), (3050, json!(1), json!(2050))];
    assert_eq!(ends(&engine), over);
    // The bots of a side that is through do not wait again.
    engine.match_started = false;
    run(&mut engine, 4050, 4100, |_| false);
    assert_eq!((waits(&engine).len(), ends(&engine).len()), (2, 2));
    // The next match has its own.
    engine.clear_bot_world();
    run(&mut engine, 4150, 4200, |_| false);
    assert_eq!((waits(&engine).len(), ends(&engine).len()), (4, 2));

    // The bunkers are what is missing.
    let mut engine = opening(1, &PLACES);
    let mut mode = crate::acquisition_structural::connected_tests::fixture()
        .acquisition_gameplay
        .take();
    crate::acquisition_gameplay_engine::test_support::unstart(mode.as_mut().unwrap());
    engine.acquisition_gameplay = mode;
    place_all(&mut engine);
    let why = json!("bunkers_not_up");
    let both = [(1000, json!(0), why.clone()), (1000, json!(1), why)];
    assert_eq!(waits(&engine), both);

    // Nobody waits, or waits do not concern the guns.
    for (starts, match_started) in [(None, true), (Some("0"), false)] {
        let mut engine = opening(2, &PLACES);
        set(&mut engine, Some("turrets"), starts);
        engine.match_started = match_started;
        place_all(&mut engine);
        assert_eq!(engine.bot_registry.bots.len(), 15);
        assert!(waits(&engine).is_empty() && ends(&engine).is_empty());
    }
}

#[test]
fn a_leaders_order_takes_a_bot_that_started_at_its_gun() {
    let mut engine = opening(2, &PLACES);
    place_all(&mut engine);
    let (gun, bot) = starters(&engine)[0];
    let own = squad(&engine, bot);
    let ordered = &mut engine.bot_registry.director.squad_orders.ordered;
    ordered.insert(own);
    tick(&mut engine, 1050);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(gun, bot, "squad_order".to_owned())]
    );
    assert!(at_work(&engine, bot));
}

#[test]
fn nobody_else_bumps_into_the_place_a_gunner_left() {
    let mut engine = opening(2, &PLACES);
    set(&mut engine, Some("turrets"), Some("0"));
    place_all(&mut engine);
    switch_on(&mut engine);
    // The bodies of this tick, as they are before the gunners go.
    let body = engine.bot_movement_body();
    let mut actors = crate::actor_collision::ActorGrid::default();
    for &bot in engine.bot_registry.bots.keys() {
        let here = point(feet(&engine, bot));
        bot_registry::reserve_pose(&mut actors, bot, here, body).unwrap();
    }
    let all = engine.bot_registry.bots.keys().copied().collect();
    engine
        .start_first_bots(1, &all, true, &mut actors, at(1000), 1)
        .unwrap();
    let started = starters(&engine);
    assert_eq!(started.len(), 2);
    for (_, bot) in started {
        let taken = |place| actors.occupied(u16::MAX, point(place), body).unwrap();
        assert!(taken(feet(&engine, bot)));
        assert!(!taken(normal_place(&engine, bot)));
    }
}

#[test]
fn a_bot_with_a_goal_of_its_own_does_not_set_out_from_its_gun() {
    // It waits beside its gun for the player there.
    let mut engine = opening(2, &PLACES);
    destroy(&mut engine, 6);
    walk_to(&mut engine, [20., 0., 23.]);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.autonomous = false;
    for slot in &mut config.slots {
        slot.goal = Some(position([30., 0., 30.]));
    }
    let walks = |engine: &World, bot: u16| {
        let target = &engine.bot_registry.bots[&bot].target;
        target.pending_move.is_some()
    };
    place_all(&mut engine);
    let bot = walker(&engine, 5).unwrap();
    assert_eq!(starters(&engine), [(5, bot)]);
    assert!(!walks(&engine, bot), "as the others do in the same tick");
    let mut bots = engine.bot_registry.bots.keys();
    assert!(bots.any(|&bot| walks(&engine, bot)));
    run(&mut engine, 1050, 3000, |_| false);
    assert!(!walks(&engine, bot));
}

#[test]
fn a_start_that_cannot_be_recorded_moves_nobody() {
    let mut engine = opening(2, &PLACES);
    place_all(&mut engine);
    let log = engine.writer.clone();
    let first = log
        .windows(16)
        .position(|text| text == b"\"bot_crew_start\"")
        .expect("a record");
    let row = log[..first].iter().rposition(|&c| c == b'\n').unwrap() + 1;
    // The log is full just before it.
    let full = engine.written - (log.len() - row) as u64;
    let mut engine = opening(2, &PLACES);
    engine.max_log = full;
    engine.active.as_mut().unwrap().last_event = at(1000);
    let refused = engine.tick_bots(at(1000), 1);
    assert_eq!(refused.err(), Some("log_limit_reached"));
    assert_eq!(engine.written, full);
    for &bot in engine.bot_registry.bots.keys() {
        assert_eq!(feet(&engine, bot), normal_place(&engine, bot));
        assert!(!engine.bot_registry.bots[&bot].on_crew_duty());
    }
    let posts = &engine.bot_crews.posts;
    assert!(posts.iter().all(|post| post.duty.crew().is_none()));
}
