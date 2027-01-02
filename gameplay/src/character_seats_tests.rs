//! SYNTHETIC bots in hospital and ground seats: every "is this seat taken?"
//! check sees them. Nothing seats a bot here but `sit`.
use super::*;
use crate::{
    ground_seats::PassengerSeat,
    hospital_turrets::tests::{enable_synthetic_hospital_turrets, equip_synthetic_hospital_turret},
    spawn_progression::{
        dispatch,
        tests::ground_vehicle_runtime::domination_ground_driver::{
            driver_engine, ready_on_foot, squad_owned_apc_engine,
        },
    },
    structures::domination_bunker_seat_tests::fixture_for_mode,
};

/// Two hospitals (5 and 6) with turrets, a player on foot beside them, a flat
/// floor, a 2.12 dialect with bot crews on, and one living bot of the
/// hospitals' side in squad 17. Returns the bot's index.
pub(crate) fn fixture(game_type: u8) -> (Engine<Vec<u8>>, u16) {
    let mut engine = fixture_for_mode(game_type);
    enable_synthetic_hospital_turrets(&mut engine);
    engine.collision_world = Some(floor(engine.map_name()));
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret"), None, None)
            .unwrap()
            .with_bot_crews(Some("turrets"))
            .unwrap(),
    ));
    let faction = engine
        .bunker_world
        .as_ref()
        .unwrap()
        .hospital(5)
        .unwrap()
        .faction;
    let bot = add_bot(&mut engine, 17, faction);
    (engine, bot)
}

pub(crate) fn sit(engine: &mut Engine<Vec<u8>>, bot: u16, seat: SeatIdentity) {
    engine.bot_registry.bots.get_mut(&bot).unwrap().seat = Some(BotSeat::at(seat, Duration::ZERO));
}

/// A living bot of `squad`, under an index no player of the fixtures has.
pub(crate) fn add_bot(engine: &mut Engine<Vec<u8>>, squad: u16, faction: u8) -> u16 {
    let donor = bot_registry::identity_tests::populated_engine("Synthetic Crew");
    let (index, mut bot) = donor
        .bot_registry
        .bots
        .into_iter()
        .find(|(_, bot)| bot.target.squad.team() == 1)
        .unwrap();
    assert!(bot.health > 0 && bot.seat.is_none());
    bot.target.squad = replication::SquadAddress::from_index(squad).unwrap();
    bot.target.faction = faction;
    assert!(
        engine
            .peers
            .values()
            .chain(engine.active.iter())
            .all(|actor| actor.reservation.player != index)
    );
    assert!(engine.bot_registry.bots.insert(index, bot).is_none());
    index
}

fn floor(map: &str) -> collision::CollisionWorld {
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"floor","triangles":[[0,1,2],[0,2,3]],
                "vertices_xyz":[[0.,0.,0.],[0.,0.,60.],[60.,0.,60.],[60.,0.,0.]]}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

fn bunker(seat: u8) -> SeatIdentity {
    SeatIdentity::Bunker {
        index: Some(5),
        seat,
    }
}
fn ground(vehicle_index: u16, seat: u8) -> SeatIdentity {
    SeatIdentity::Ground(PassengerSeat {
        vehicle_index,
        seat,
    })
}
/// Asks for `seat` as the active player, and returns the logged refusal.
fn mount(engine: &mut Engine<Vec<u8>>, vehicle: u32, seat: u32, now: u64) -> Option<String> {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [vehicle, seat, 0x0380_0000 | u32::from(player)] {
        wire.extend(word.to_be_bytes());
    }
    dispatch(engine, &wire, now).unwrap();
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["decoded"]["type"] == "mount_seat")
        .unwrap()["gameplay_denial"]
        .as_str()
        .map(str::to_owned)
}

#[test]
fn a_seated_bot_blocks_its_bunker_seat_and_counts_as_an_occupant() {
    let (mut engine, bot) = fixture(2);
    sit(
        &mut engine,
        bot,
        SeatIdentity::Bunker {
            index: Some(5),
            seat: 12,
        },
    );
    let world = engine.bunker_world.clone().unwrap();
    let hospital = world.hospital(5).unwrap();
    assert_eq!(engine.bunker_passenger_seat(&hospital, 0), Ok(11));
    assert_eq!(
        engine
            .bunker_occupants(5, Count::Everyone)
            .collect::<Vec<_>>(),
        [(12, bot)]
    );
    assert_eq!(engine.bunker_occupants(5, Count::PlayersOnly).count(), 0);
    assert_eq!(engine.bunker_occupants(6, Count::Everyone).count(), 0);
}

#[test]
fn a_bot_gunner_owns_the_bunker_and_its_turret() {
    let (mut engine, bot) = fixture(2);
    sit(
        &mut engine,
        bot,
        SeatIdentity::Bunker {
            index: Some(5),
            seat: 0,
        },
    );
    let owner = engine.bunker_ownership_after(5, u16::MAX, None);
    assert_eq!((owner.owner, owner.turret_owner), (bot, bot));
    // A player boarding a passenger seat does not take the bot's turret.
    let owner = engine.bunker_ownership_after(5, 0, Some(3));
    assert_eq!((owner.owner, owner.turret_owner), (bot, bot));
}

#[test]
fn a_seated_bot_counts_toward_a_ground_vehicle() {
    // APC 0 is the spawn point of squad 1 only; the player is in squad 0.
    let mut engine = squad_owned_apc_engine();
    ready_on_foot(&mut engine, 0, 10);
    let bot = add_bot(&mut engine, 1, 1);
    let mut vehicle = engine.current_ground_vehicle(0).unwrap();
    // One place more than the eight held for squad 1.
    vehicle.maximum_occupancy = Some(9);
    let reserved = |engine: &Engine<Vec<u8>>, vehicle: &ground_vehicles::Creation| {
        engine.ground_seat_reserved_for_other_squads(
            vehicle,
            engine.active.as_ref().unwrap(),
            Count::Everyone,
        )
    };
    let seat = engine.ground_passenger_seat(&vehicle).unwrap();
    assert!(!reserved(&engine, &vehicle));

    sit(&mut engine, bot, SeatIdentity::Ground(seat));
    assert_eq!(engine.ground_occupants(0, Count::Everyone).count(), 1);
    assert_eq!(engine.ground_occupants(1, Count::Everyone).count(), 0);
    let next = engine.ground_passenger_seat(&vehicle).unwrap();
    assert_ne!(next, seat);
    assert!(!engine.ground_occupancy_full(&vehicle, Count::Everyone));
    // The owning squad's bot fills one of its held places, so the open place
    // stays open; a bot of any other squad takes it.
    assert!(!reserved(&engine, &vehicle));
    engine.bot_registry.bots.get_mut(&bot).unwrap().target.squad =
        replication::SquadAddress::from_index(2).unwrap();
    assert!(reserved(&engine, &vehicle));

    vehicle.maximum_occupancy = Some(1);
    assert!(engine.ground_occupancy_full(&vehicle, Count::Everyone));
    assert_eq!(engine.ground_passenger_seat(&vehicle), None);
}

#[test]
fn seat_holders_lists_players_and_bots_with_their_squad_and_world() {
    let (mut engine, bot) = fixture(2);
    assert_eq!(engine.seat_holders().count(), 0);
    let actor = engine.active.as_mut().unwrap();
    actor.reservation.world = 7;
    actor.mounted_bunker = Some(5);
    actor.mounted_seat = Some(3);
    sit(&mut engine, bot, bunker(0));
    assert!(engine.bot_registry.bots[&bot].seated());
    assert!(engine.accepts_subscription_world(7));
    let holder = |character, seat, squad, bot| SeatHolder {
        character,
        seat: bunker(seat),
        squad,
        world: 7,
        bot,
        unseen: false,
    };
    assert_eq!(
        engine.seat_holders().collect::<Vec<_>>(),
        [holder(0, 3, 16, false), holder(bot, 0, 17, true)]
    );
    assert_eq!(
        engine
            .bunker_occupants(5, Count::PlayersOnly)
            .collect::<Vec<_>>(),
        [(3, 0)]
    );
}

#[test]
fn a_bot_is_shown_in_the_seat_it_holds() {
    for (seat, user_data) in [(bunker(0), [13, 5, 0]), (ground(8, 1), [1, 8, 1])] {
        let held = BotSeat::at(seat, Duration::ZERO);
        assert_eq!(held.shown(), seat);
        let state = held.state();
        assert_eq!((state.state, state.user_data), (14, user_data));
    }
}

/// The seat check alone: with bot crews on, the bot makes room before it
/// (`make_room_for_player`, bot_crews_tests.rs).
#[test]
fn a_player_is_refused_a_bots_bunker_seat_and_a_full_bunker() {
    let (mut engine, bot) = fixture(2);
    engine.v212 = None;
    sit(&mut engine, bot, bunker(12));
    assert_eq!(
        mount(&mut engine, 0x0d00_0005, 12, 1000).as_deref(),
        Some("bunker_seat_occupied")
    );
    // Twelve bots fill its twelve places; the gun is still free.
    let crew = engine.bot_registry.bots[&bot].clone();
    for seat in 1..12 {
        let other = 20 + u16::from(seat);
        engine.bot_registry.bots.insert(other, crew.clone());
        sit(&mut engine, other, bunker(seat));
    }
    assert_eq!(
        mount(&mut engine, 0x0d00_0005, 0, 1010).as_deref(),
        Some("bunker_seats_full")
    );
    engine.bot_registry.bots.remove(&bot);
    assert_eq!(mount(&mut engine, 0x0d00_0005, 0, 1020), None);
}

#[test]
fn a_bot_in_a_players_bunker_seat_ends_its_exclusive_hold() {
    for (seat, exclusive) in [(11, true), (0, false)] {
        let (mut engine, bot) = fixture(2);
        equip_synthetic_hospital_turret(&mut engine, 5);
        sit(&mut engine, bot, bunker(seat));
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(
            engine
                .prepare_hospital_redeploy(actor, Duration::from_millis(1000))
                .err(),
            (!exclusive).then_some("hospital_redeploy_occupant_unbound")
        );
        engine.revoke_inactive_hospital_turrets();
        assert_eq!(
            engine.bunker_world.as_ref().unwrap().hospital_turrets[&5].has_grant(),
            exclusive
        );
    }
}

#[test]
fn a_bot_at_the_wheel_owns_the_vehicle_while_it_lives() {
    let mut engine = driver_engine(0);
    ready_on_foot(&mut engine, 0, 10);
    let bot = add_bot(&mut engine, 0, 1);
    sit(&mut engine, bot, ground(0, 2));
    assert_eq!(engine.ground_driver_owner(0), None);
    sit(&mut engine, bot, ground(0, 0));
    assert_eq!(engine.ground_driver_owner(0), Some(bot));
    // Clients are never told so.
    assert_eq!(engine.ground_shown_owner(0), ground_vehicles::SERVER_OWNER);
    assert_eq!(engine.ground_driver_owner(1), None);
    engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
    assert_eq!(engine.ground_driver_owner(0), None);
}

/// The seat check alone: the bot makes room before it
/// (`make_ground_room_for_player`, bot_ground_seats_tests.rs).
#[test]
fn a_bots_ground_seat_is_taken_until_the_bot_makes_room() {
    let mut engine = driver_engine(0);
    ready_on_foot(&mut engine, 0, 10);
    let bot = add_bot(&mut engine, 0, 1);
    sit(&mut engine, bot, ground(0, 9));
    let request = crate::events::seats::GroundMountRequest {
        vehicle: 0,
        seat: 9,
        character: 0x0380_0000,
        accepted_route: true,
        history_available: true,
    };
    let denial = |count| {
        let actor = engine.active.as_ref().unwrap();
        engine.ground_mount_denial(actor, &request, count, Duration::from_millis(20))
    };
    let taken = Some("ground_passenger_seat_occupied");
    assert_eq!(denial(Count::Everyone), taken);
    assert_eq!(denial(Count::PlayersOnly), None);
    assert_eq!(mount(&mut engine, 0x0100_0000, 8, 30), None);
    let association = |engine: &Engine<Vec<u8>>| {
        engine
            .ground_redeploy_association(engine.active.as_ref().unwrap())
            .err()
    };
    assert_eq!(association(&engine), None);
    sit(&mut engine, bot, ground(0, 8));
    assert_eq!(
        association(&engine),
        Some("ground_redeploy_occupant_unbound")
    );
}

#[test]
fn a_bot_beside_the_gun_keeps_its_seat_from_the_gunner() {
    use crate::ground_turrets::tests::{equip_synthetic_ground_turret, opt_in};
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    engine
        .ground_vehicles
        .as_mut()
        .unwrap()
        .use_v212_apc_seats();
    ready_on_foot(&mut engine, 0, 10);
    equip_synthetic_ground_turret(&mut engine, 8);
    let bot = add_bot(&mut engine, 0, 1);
    let check = |engine: &Engine<Vec<u8>>| {
        let actor = engine.active.as_ref().unwrap();
        (
            engine.ground_gunner_authority(actor, 8),
            engine.ground_gunport_substitute(actor, 8, 2, std::time::Duration::from_millis(20)),
        )
    };
    let (authority, lowest) = check(&engine);
    assert!(authority);
    // A gunport request gets the lowest passenger seat no bot is in.
    sit(&mut engine, bot, ground(8, lowest.unwrap()));
    let (authority, next) = check(&engine);
    assert!(authority && next.unwrap() > lowest.unwrap());
    // A bot in the gun seat ends the player's sole claim to it.
    sit(&mut engine, bot, ground(8, 1));
    assert!(!check(&engine).0);
}
