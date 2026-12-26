//! SYNTHETIC worlds where bots man a bunker's gun and crew an Escort: the
//! invented hospital of the gunners' tests, on the attackers' side, beside the
//! captured Escort of the crews' tests. Both want the same bots.
use super::*;
use crate::{
    bot_crews::tests as guns,
    character_seats::Count,
    seated_death::SeatIdentity,
    spawn_progression::dispatch,
    structures::domination_bunker_seat_tests::{only_hospital, place_exit, place_hospital},
};

const HOSPITAL: u16 = 5;
/// Where the hospital stands, and people get out of it.
const STANDS: [f32; 3] = [85., FLOOR, 85.];
/// Five bots of three squads between the two. The first is the nearest to both.
const BETWEEN: [(u16, f32, f32); 5] = [
    (1, 90., 91.),
    (2, 86., 100.),
    (3, 84., 100.),
    (3, 86., 104.),
    (2, 84., 104.),
];

/// The second player, who is as far away as the first.
const FRIEND: u16 = 30;

/// [`camp`] with the hospital and a second player, and `crews` as the setting
/// has them.
fn both(bots: &[(u16, f32, f32)], crews: Option<&str>) -> (World, Vec<u16>) {
    let (mut engine, bots) = camp(bots);
    let me = player(&engine);
    engine.maximum_players = 64;
    ready_on_foot(&mut engine, FRIEND, START_MS - 1000);
    walk_to(&mut engine, AWAY, START_MS - 900);
    focus(&mut engine, me);
    let people = engine.bot_registry.bots.len() + 2;
    bot_registry::identity_tests::adopt_population(&mut engine, people);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.regional_team = Some(0);
    let slot = config.slots[0].clone();
    config.slots.resize(people, slot);
    let (mut donor, _) = crate::bot_seats::tests::fixture(1);
    engine.item_catalog = donor.item_catalog;
    engine.hospital_rockets = donor.hospital_rockets;
    engine.bunker_world = donor.bunker_world.take();
    let bot = &engine.bot_registry.bots[&bots[0]].target;
    let side = (bot.squad.team(), bot.faction);
    only_hospital(&mut engine, HOSPITAL, side);
    let [x, y, z] = STANDS;
    place_hospital(&mut engine, HOSPITAL, [x, y + 1.5, z]);
    place_exit(&mut engine, HOSPITAL, STANDS);
    let created = donor.active.take().unwrap().emplacement_creation;
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.emplacement_creation = created.clone();
        actor.outbound_sequence = actor.outbound_sequence.max(4);
    }
    engine.v212 = Some(match crews {
        Some(crews) => dialect(crews),
        None => protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default()
                .with_vehicles(Some("emplacement,turret,ground"), None, None)
                .unwrap(),
        ),
    });
    let mut engine = walkable(engine);
    clear(&mut engine);
    engine.writer.clear();
    (engine, bots)
}

/// Who mans the gun or is on the way there, by the gun's post.
fn at_the_gun(engine: &World) -> Option<u16> {
    if !guns::has_posts(engine) {
        return None;
    }
    guns::gunner(engine, HOSPITAL).or_else(|| guns::walker(engine, HOSPITAL))
}

/// Who is in the Escort's crew.
fn in_the_crew(engine: &World) -> Vec<u16> {
    let crews = engine.bot_vehicles.crews.values();
    crews
        .flat_map(|crew| crew.places.iter().filter_map(|place| place.crew))
        .map(|crew| crew.bot)
        .collect()
}

/// Nobody is in both crews or in two seats, no seat has two, and the one list
/// of seats has every bot once.
fn check(engine: &World) {
    let gunner = at_the_gun(engine);
    let mut crew = in_the_crew(engine);
    if let Some(gunner) = gunner {
        assert!(!crew.contains(&gunner), "{gunner} has two crews: {crew:?}");
    }
    let all = crew.len();
    crew.sort();
    crew.dedup();
    assert_eq!(crew.len(), all, "{crew:?}");
    let mut people = Vec::new();
    let mut taken = Vec::new();
    for held in engine.seat_holders() {
        assert!(!taken.contains(&held.seat), "two in {:?}", held.seat);
        taken.push(held.seat);
        if !held.unseen {
            assert!(
                !people.contains(&held.character),
                "{} twice",
                held.character
            );
            people.push(held.character);
        }
    }
    let seated = engine.bot_registry.bots.iter();
    for (bot, _) in seated.filter(|(_, bot)| bot.seated()) {
        assert!(people.contains(bot));
        assert!(gunner == Some(*bot) || crew.contains(bot));
    }
    let bunker = engine.bunker_occupants(HOSPITAL, Count::Everyone).count();
    let vehicle = engine.ground_occupants(ESCORT, Count::Everyone).count();
    assert_eq!(bunker + vehicle, people.len());
}

/// What bots do in a world tick, every 50 ms from after `from` to `to`.
fn live(engine: &mut World, from: u64, to: u64, mut look: impl FnMut(&mut World, u64)) {
    for ms in (from + 50..=to).step_by(50) {
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            actor.last_event = at(ms);
        }
        guns::tick(engine, ms);
        step(engine, ms);
        engine.tick_bots(at(ms), 1).unwrap();
        clear(engine);
        check(engine);
        look(engine, ms);
    }
}

/// Everybody has a crew and nobody is there yet; the time.
fn all_on_their_way(engine: &mut World) -> u64 {
    live(engine, START_MS, START_MS + 800, |_, _| {});
    assert_eq!(walkers(engine).len(), 5);
    START_MS + 800
}

/// The gun manned and the Escort full; the time some seconds later, and the
/// gunner.
fn all_aboard(engine: &mut World) -> (u64, u16) {
    let mut when = None;
    live(engine, START_MS, START_MS + 15_000, |engine, ms| {
        let done = guns::gunner(engine, HOSPITAL).is_some() && full(ESCORT)(engine);
        when = when.or(done.then_some(ms));
    });
    when.unwrap_or_else(|| panic!("never; {:#?}", rows(engine)));
    (START_MS + 15_000, guns::gunner(engine, HOSPITAL).unwrap())
}

#[test]
fn a_gunner_is_not_called_to_an_escort_and_its_crew_not_to_a_gun() {
    let (mut engine, bots) = both(&BETWEEN, Some("turrets,escorts"));
    let (now, gunner) = all_aboard(&mut engine);
    let mut crew = in_the_crew(&engine);
    crew.push(gunner);
    crew.sort();
    assert_eq!(crew, bots);
    // The gunner dies: nobody leaves the vehicle for the gun, and the gun has
    // nobody else.
    engine.bot_registry.bots.get_mut(&gunner).unwrap().health = 0;
    engine.release_bot_seat(gunner, at(now)).unwrap();
    live(&mut engine, now, now + 15_000, |engine, _| {
        assert_eq!(at_the_gun(engine), None);
    });
    assert_eq!(engine.bots_aboard(ESCORT).count(), 4);
    assert_eq!(guns::crew_rows(&engine, "bot_crew_assigned").len(), 1);
    // One of the crew dies: the gunner is not called to its place.
    let (mut engine, bots) = both(&BETWEEN, Some("turrets,escorts"));
    let (now, gunner) = all_aboard(&mut engine);
    let (_, passenger) = *seats(&engine, ESCORT).last().unwrap();
    engine.bot_registry.bots.get_mut(&passenger).unwrap().health = 0;
    engine.release_bot_seat(passenger, at(now)).unwrap();
    live(&mut engine, now, now + 5000, |engine, _| {
        assert_eq!(guns::gunner(engine, HOSPITAL), Some(gunner));
        assert_eq!(engine.bots_aboard(ESCORT).count(), 3);
    });
    assert!(bots.contains(&passenger));
}

#[test]
fn an_order_lets_the_gunner_and_the_crew_go() {
    for walking in [false, true] {
        let (mut engine, bots) = both(&BETWEEN, Some("turrets,escorts"));
        let now = if walking {
            all_on_their_way(&mut engine)
        } else {
            all_aboard(&mut engine).0
        };
        let gunner = at_the_gun(&engine).unwrap();
        for squad in 1..=3 {
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(squad);
            orders.current.insert(squad, Some(GATE));
        }
        live(&mut engine, now, now + 50, |_, _| {});
        assert_eq!(at_the_gun(&engine), None);
        assert_eq!(
            guns::crew_rows(&engine, "bot_crew_released"),
            [(HOSPITAL, gunner, "squad_order".into())]
        );
        assert!(!engine.hospital_turret(HOSPITAL).unwrap().has_grant());
        // The vehicle has to stop for its driver first. Then its crew gets out,
        // and it may call anyone again: an order from before keeps nobody.
        live(&mut engine, now + 50, now + 5000, |_, _| {});
        let mut left = records(&engine, "bot_seat");
        left.extend(events(&engine, "released"));
        let mut called: Vec<_> = left
            .iter()
            .filter(|row| row["reason"] == "squad_order")
            .map(|row| row["object_index"].as_u64().unwrap() as u16)
            .collect();
        called.push(gunner);
        called.sort();
        called.dedup();
        assert_eq!(called, bots, "{walking}: {:#?}", rows(&engine));
    }
}

#[test]
fn a_player_taking_the_gun_and_one_taking_the_wheel_at_once_both_get_it() {
    for gun_first in [true, false] {
        let (mut engine, _) = both(&BETWEEN, Some("turrets,escorts"));
        let me = player(&engine);
        let (now, gunner) = all_aboard(&mut engine);
        let (WHEEL, driver) = seats(&engine, ESCORT)[0] else {
            panic!("nobody drives")
        };
        let take_gun = |engine: &mut World, seen: &mut Clients| {
            focus(engine, me);
            let [x, y, z] = STANDS;
            walk_to(engine, [x, y, z + 1.], now + 10);
            let mut wire = 0x0216u16.to_be_bytes().to_vec();
            for word in [
                0x0d00_0000 | u32::from(HOSPITAL),
                0,
                0x0380_0000 | u32::from(me),
            ] {
                wire.extend(word.to_be_bytes());
            }
            let replies = dispatch(engine, &wire, now + 20).unwrap();
            seen.read(engine, replies);
        };
        let take_wheel = |engine: &mut World, seen: &mut Clients| {
            focus(engine, FRIEND);
            let at = pose(engine, ESCORT).position;
            walk_to(engine, [at.x + 1., FLOOR, at.z + 4.], now + 10);
            assert_eq!(ask(engine, seen, ESCORT, WHEEL, now + 20), None);
        };
        let mut seen = Clients::default();
        if gun_first {
            take_gun(&mut engine, &mut seen);
            take_wheel(&mut engine, &mut seen);
        } else {
            take_wheel(&mut engine, &mut seen);
            take_gun(&mut engine, &mut seen);
        }
        let holder = |seat| {
            let mut held = engine.seat_holders().filter(|held| held.seat == seat);
            held.next().map(|held| (held.character, held.bot))
        };
        let gun = SeatIdentity::Bunker {
            index: Some(HOSPITAL),
            seat: 0,
        };
        assert_eq!(holder(gun), Some((me, false)));
        assert_eq!(
            holder(SeatIdentity::Ground(in_seat(ESCORT, WHEEL))),
            Some((FRIEND, false))
        );
        for bot in [gunner, driver] {
            assert!(engine.bot_registry.bots[&bot].health > 0);
        }
        focus(&mut engine, me);
        // Both keep them, and the bots go on with what is left to them.
        live(&mut engine, now, now + 2000, |engine, _| {
            assert_eq!(at_the_gun(engine), None);
            assert_eq!(engine.bot_driver(ESCORT), None);
        });
    }
}

#[test]
fn each_value_alone_has_its_own_crews_only() {
    for (crews, gun, vehicle) in [
        (None, false, false),
        (Some("turrets"), true, false),
        (Some("escorts"), false, true),
        (Some("turrets,escorts"), true, true),
    ] {
        let (mut engine, _) = both(&BETWEEN, crews);
        live(&mut engine, START_MS, START_MS + 5000, |engine, _| {
            assert_eq!(guns::has_posts(engine), gun);
            assert_eq!(!engine.bot_vehicles.crews.is_empty(), vehicle);
        });
        assert_eq!(at_the_gun(&engine).is_some(), gun, "{crews:?}");
        assert_eq!(in_the_crew(&engine).is_empty(), !vehicle, "{crews:?}");
        let said = |op| !records(&engine, op).is_empty();
        assert_eq!(said("bot_crew_assigned"), gun);
        assert_eq!(said("bot_vehicle_crew"), vehicle);
        assert_eq!(said("bot_seat"), gun || vehicle);
    }
}

#[test]
fn what_empties_the_world_or_its_seats_forgets_both_crews() {
    for all in [true, false] {
        for walking in [true, false] {
            let (mut engine, _) = both(&BETWEEN, Some("turrets,escorts"));
            if walking {
                all_on_their_way(&mut engine);
            } else {
                all_aboard(&mut engine);
            }
            if all {
                engine.clear_bot_world();
            } else {
                engine.clear_seated_bots();
            }
            assert!(!guns::has_posts(&engine) && engine.bot_vehicles.idle());
            assert!(walkers(&engine).is_empty());
            assert_eq!(engine.seat_holders().count(), 0);
            assert!(!engine.hospital_turret(HOSPITAL).unwrap().has_grant());
            let left = if all || !walking { 0 } else { 5 };
            assert_eq!(engine.bot_registry.bots.len(), left);
            let ways = engine.bot_registry.bots.values();
            assert!(ways.clone().all(|bot| bot.target.pending_move.is_none()));
        }
    }
}
