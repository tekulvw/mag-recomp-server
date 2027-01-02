//! SYNTHETIC bots in the seats of an Escort and an APC, and the players who
//! want those seats. Every map, vehicle and number here is invented.
//!
//! [`Client`] reads the packets a player is really sent, one at a time and in
//! order, and never sees two people in one seat.
use super::*;
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};
use crate::{
    acquisition_ground_runtime::Pose,
    bot_registry::identity_tests::adopt_population,
    bot_seats::tests::{at, life, position, records, shown_state, stand, tick},
    character_seats::tests::add_bot,
    replication::{BitReader, ObjectUpdate},
    seated_death::tests::inventory_version,
    spawn_progression::{
        dispatch,
        tests::{
            dynamic_bodies::acquisition_gameplay_tests::delivery::delivery_fixture,
            ground_vehicle_runtime::{
                domination_ground_driver::{driver_engine, ready_on_foot},
                escort_driver_engine, ground_driver_relay, two_escorts_engine,
            },
        },
    },
};
use std::collections::BTreeMap;

const WHEEL: u8 = 0;
const GUN: u8 = 1;
const NOBODY: u16 = u16::MAX;
/// The fixture floor's height.
const FLOOR: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VehicleFixture {
    /// Acquisition: vehicle 4, with two passenger seats and room for two.
    Escort,
    /// Domination: vehicle 8, with eight passenger seats and room for eight.
    Apc,
}
use VehicleFixture::{Apc, Escort};

/// A vehicle with a wheel and a gun at (100, 3, 100) on a floor, the bodies of
/// people and vehicles, a 2.12 dialect that sends vehicles, one player of its
/// side on foot who has met everything, and one bot of its side on foot 5 m
/// from it. Returns the vehicle's and the bot's index.
pub(crate) fn fixture(kind: VehicleFixture) -> (Engine<Vec<u8>>, u16, u16) {
    match kind {
        Escort => fixture_in(escort_driver_engine(), kind, 4),
        Apc => fixture_in(driver_engine(8), kind, 8),
    }
}

fn fixture_in(
    mut engine: Engine<Vec<u8>>,
    kind: VehicleFixture,
    vehicle: u16,
) -> (Engine<Vec<u8>>, u16, u16) {
    crate::ground_turrets::tests::opt_in(&mut engine, vehicle);
    if kind == Apc {
        ready_on_foot(&mut engine, 0, 10);
    }
    engine.dynamic_body_resources = Some(bodies());
    engine.collision_world = Some(ground(engine.map_name(), 0., &[]));
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap(),
    ));
    let bot = add_bot(&mut engine, 1, 1);
    let known = engine.bot_registry.bots.get_mut(&bot).unwrap();
    known.target.object_index = bot;
    stand(&mut engine, bot, [95., FLOOR, 100.]);
    adopt_population(&mut engine, 3);
    meet(&mut engine, bot);
    walk_to(&mut engine, [104., FLOOR, 96.], 20);
    engine.active.as_mut().unwrap().pending_shared.clear();
    (engine, vehicle, bot)
}

/// A body for people, and one for every ground vehicle of either fixture.
pub(crate) fn bodies() -> dynamic_collision_runtime::Resources {
    use dynamic_collision_runtime::{RuntimeBindings, VehicleBinding};
    let mut donor = delivery_fixture();
    let catalog = donor.dynamic_body_resources.take().unwrap().catalog;
    let engine = driver_engine(8);
    let mut kinds: Vec<_> = engine
        .ground_vehicles
        .as_ref()
        .unwrap()
        .creations()
        .map(|vehicle| (vehicle.vehicle_type_token, vehicle.faction))
        .collect();
    kinds.sort();
    kinds.dedup();
    let bindings = RuntimeBindings {
        character_template: "invented-character".into(),
        vehicles: kinds
            .into_iter()
            .map(|(vehicle_type_token, faction)| VehicleBinding {
                vehicle_type_token,
                faction,
                template: "invented-vehicle".into(),
                hulk_template: None,
            })
            .collect(),
    };
    engine
        .with_dynamic_collision_bodies(catalog, bindings)
        .unwrap()
        .dynamic_body_resources
        .take()
        .unwrap()
}

/// The items a bot carries, which a client that meets it is told.
fn issue_kits(engine: &mut Engine<Vec<u8>>) {
    let donor = bot_registry::identity_tests::populated_engine("Synthetic Kits");
    engine.item_catalog = donor.item_catalog;
}

/// Every connected player has been shown `bot`.
pub(crate) fn meet(engine: &mut Engine<Vec<u8>>, bot: u16) {
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        std::sync::Arc::make_mut(&mut actor.created_bots).insert(bot);
        let id = &actor.reservation.id;
        engine.bot_registry.known_for_test(id).insert(bot);
    }
}

/// Another bot of the vehicle's side, on foot in the open.
pub(crate) fn another_bot(engine: &mut Engine<Vec<u8>>, bot: u16, squad: u16) -> u16 {
    let index = *engine.bot_registry.bots.keys().next_back().unwrap() + 1;
    let mut other = engine.bot_registry.bots[&bot].clone();
    other.target.object_index = index;
    other.target.squad = replication::SquadAddress::from_index(squad).unwrap();
    other.seat = None;
    engine.bot_registry.bots.insert(index, other);
    let along = 85. + f32::from(index % 16) * 2.;
    stand(engine, index, [along, FLOOR, 85.]);
    meet(engine, index);
    index
}

/// A floor 40 m square round (100, 2, 100) that rises by `slope` metres per
/// metre along +x, with solid `boxes` (min, max) on it.
fn ground(map: &str, slope: f64, boxes: &[([f64; 3], [f64; 3])]) -> collision::CollisionWorld {
    let y = |x: f64| 2. + slope * (x - 100.);
    let mut vertices = vec![
        [80., y(80.), 80.],
        [80., y(80.), 120.],
        [120., y(120.), 80.],
        [120., y(120.), 120.],
    ];
    let mut triangles = vec![[0, 1, 2], [2, 1, 3]];
    for (lo, hi) in boxes {
        let n = vertices.len();
        vertices.extend((0..8).map(|k| -> [f64; 3] {
            std::array::from_fn(|axis| {
                if k >> axis & 1 == 0 {
                    lo[axis]
                } else {
                    hi[axis]
                }
            })
        }));
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            triangles.push([n + a, n + b, n + c]);
            triangles.push([n + a, n + c, n + d]);
        }
    }
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[],
                "physics_regions":[{"min":[79.,-20.,79.],"max":[121.,30.,121.],
                    "ground_verified":true,"obstacles_verified":true,
                    "provenance":["synthetic floor"]}]},
            "instances":[{"id":"ground","triangles":triangles,"vertices_xyz":vertices}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// Two lids over the whole floor, and nobody can stand under either, apart from
/// the vehicle. Who stands on top is not in the open from it.
fn no_room(engine: &mut Engine<Vec<u8>>) {
    let lids = [(2.6, 3.), (4.2, 4.6)].map(|(low, high)| ([80., low, 80.], [120., high, 120.]));
    engine.collision_world = Some(ground(engine.map_name(), 0., &lids));
}

/// The rotation by `degrees` about `axis`.
pub(crate) fn turned(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let (sin, cos) = (degrees.to_radians() / 2.).sin_cos();
    [axis[0] * sin, axis[1] * sin, axis[2] * sin, cos]
}

pub(crate) fn put_vehicle(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u16,
    at: [f32; 3],
    rotation: [f32; 4],
) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(vehicle).unwrap().key;
    let pose = Pose {
        position: position(at),
        rotation,
    };
    runtime.force_pose(key, pose).unwrap();
}

/// What one player's client believes, from what it was sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Client {
    /// Where it shows each character: (vehicle, or 128 + bunker, seat), or None
    /// on foot or dead.
    seats: BTreeMap<u16, Option<(u8, u8)>>,
    places: BTreeMap<u16, CharacterPosition>,
    wheels: BTreeMap<u16, u16>,
    guns: BTreeMap<u16, u16>,
    pub(crate) vehicles: BTreeMap<u16, CharacterPosition>,
}

impl Client {
    pub(crate) fn read(&mut self, wire: &[u8], profile: wire_profile::WireProfile) {
        let Ok(update) = ObjectUpdate::decode_with_profile(wire, profile) else {
            return;
        };
        let mask = update.header.object_type_mask;
        if mask & (1 << 1 | 1 << 3) == 0 {
            return;
        }
        let mut bits = BitReader::with_profile(wire, profile);
        bits.position = profile.header_bits();
        if mask & 1 << 1 != 0 {
            while bits.read(1) == Ok(1) {
                self.read_vehicle(&mut bits);
            }
        }
        if mask & 1 << 3 != 0 {
            let index = {
                assert_eq!(bits.read(1), Ok(1));
                bits.read(16).unwrap() as u16
            };
            let active = bits.read(2).unwrap();
            if active == 3 {
                self.meet(index, &mut bits, profile);
            } else if active == 2 {
                // It is gone.
                self.seats.remove(&index);
                self.places.remove(&index);
            } else {
                assert_eq!(active, 0, "an update of who {index} is");
                self.read_changes(index, &mut bits);
            }
        }
        // Nobody is ever shown a seat with two people in it.
        let mut shown: Vec<_> = self.seats.values().flatten().collect();
        let people = shown.len();
        shown.sort();
        shown.dedup();
        assert_eq!(shown.len(), people, "two in one seat: {self:?}");
    }

    /// Once all is read, nobody shown on foot or dead owns a gun or a wheel. A
    /// gunner's death and the gun's new owner come one after the other.
    fn settled(&self) {
        for owner in self.wheels.values().chain(self.guns.values()) {
            assert!(
                self.seats.get(owner).is_none_or(Option::is_some),
                "{owner} owns a wheel or gun on foot: {self:?}"
            );
        }
    }

    /// A character's seat and place, which come before all the rest of a row
    /// but its name. Every update has only one row.
    fn read_changes(&mut self, index: u16, bits: &mut BitReader<'_>) {
        for field in 2..22 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            match field {
                4 => {
                    let state = bits.read(8).unwrap() & 63;
                    let data: [u8; 3] = std::array::from_fn(|_| bits.read(8).unwrap() as u8);
                    self.seats
                        .insert(index, (state == 14).then(|| shown_seat(data)));
                }
                5 => {
                    let place = read_place(bits);
                    self.places.insert(index, place);
                }
                6.. => return,
                _ => panic!("character field {field}"),
            }
        }
    }

    /// The whole state of a character this client had not met.
    fn meet(&mut self, index: u16, bits: &mut BitReader<'_>, profile: wire_profile::WireProfile) {
        assert_eq!(bits.read(1), Ok(1)); // Owner.
        bits.read(16).unwrap();
        assert_eq!(bits.read(2), Ok(1)); // CharacterInfo.
        bits.position += profile.team_bits() + 16;
        let name = bits.read(16).unwrap() as usize;
        bits.position += 8 * name + 16 + 16 + 32 + 36 * 8;
        assert_eq!(bits.read(1), Ok(1)); // State.
        let state = bits.read(8).unwrap() & 63;
        let data: [u8; 3] = std::array::from_fn(|_| bits.read(8).unwrap() as u8);
        self.seats
            .insert(index, (state == 14).then(|| shown_seat(data)));
    }

    fn read_vehicle(&mut self, bits: &mut BitReader<'_>) {
        let index = bits.read(16).unwrap() as u16;
        for field in 0..30 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            match field {
                1 => {
                    let owner = bits.read(16).unwrap() as u16;
                    self.wheels.insert(index, owner);
                }
                6 => {
                    let owner = bits.read(16).unwrap() as u16;
                    self.guns.insert(index, owner);
                }
                10 => {
                    inventory_version(bits).unwrap();
                }
                25 => {
                    let place = read_place(bits);
                    self.vehicles.insert(index, place);
                }
                0 | 27 | 29 => bits.position += 1,
                3 => bits.position += 32,
                4 | 5 | 19 | 21 => bits.position += 8,
                7 | 20 => bits.position += 16,
                8 => bits.position += 11,
                9 | 28 => bits.position += 10,
                11 | 12 => bits.position += 24,
                18 => bits.position += 120,
                26 => bits.position += 44,
                _ => panic!("vehicle field {field}"),
            }
        }
    }

    pub(crate) fn seat(&self, character: u16) -> Option<u8> {
        self.seats.get(&character).copied()?.map(|(_, seat)| seat)
    }
}

/// The seat in a state's data: the family of what it is in, its index, the seat.
fn shown_seat([family, index, seat]: [u8; 3]) -> (u8, u8) {
    match family {
        1 => (index, seat),
        13 => (128 + index, seat),
        _ => panic!("a seat of family {family}"),
    }
}

fn read_place(bits: &mut BitReader<'_>) -> CharacterPosition {
    let x = bits.read(16).unwrap() as f32 / 32.;
    let sign = if bits.read(1).unwrap() == 0 { 1. } else { -1. };
    let y = sign * bits.read(16).unwrap() as f32 / 32.;
    let z = bits.read(16).unwrap() as f32 / 32.;
    CharacterPosition { x, y, z }
}

pub(crate) fn player(engine: &Engine<Vec<u8>>) -> u16 {
    engine.active.as_ref().unwrap().reservation.player
}

pub(crate) fn focus(engine: &mut Engine<Vec<u8>>, player: u16) {
    let id = format!("synthetic-reservation-{player:04}");
    if engine.active.as_ref().unwrap().reservation.id != id {
        let next = engine.peers.remove(&id).unwrap();
        let actor = engine.active.replace(next).unwrap();
        engine.peers.insert(actor.reservation.id.clone(), actor);
    }
}

/// The clients of all connected players. Reading one that is not there fails.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Clients(pub(crate) BTreeMap<u16, Client>);

impl std::ops::Index<u16> for Clients {
    type Output = Client;
    fn index(&self, player: u16) -> &Client {
        &self.0[&player]
    }
}

impl Clients {
    /// The server's reply to one request, as it leaves: the answer, then what
    /// else waits for each player and fits.
    pub(crate) fn read(
        &mut self,
        engine: &mut Engine<Vec<u8>>,
        answer: Vec<OutboundMessage>,
    ) -> bool {
        let frames = engine.drain_shared(answer, 1).unwrap();
        for frame in &frames {
            let wire = protocol::decode_hex(&frame.payload_hex);
            let client = self.0.entry(frame.player_id).or_default();
            client.read(&wire, engine.wire_profile);
        }
        !frames.is_empty()
    }

    /// Everyone reads all that waits for them.
    fn catch_up(&mut self, engine: &mut Engine<Vec<u8>>) {
        for _ in 0..50 {
            if !self.read(engine, Vec::new()) {
                self.0.values().for_each(Client::settled);
                return;
            }
        }
        panic!("the queues do not empty");
    }
}

/// The active player's client sends one update, as it does while idle.
fn update(engine: &mut Engine<Vec<u8>>, now: u64) -> Vec<OutboundMessage> {
    let header = replication::UpdateHeader {
        sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: now as u32,
    };
    let wire = ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap();
    dispatch(engine, &wire, now).unwrap()
}

/// The active player is on foot at `to`, and its client says so.
pub(crate) fn walk_to(engine: &mut Engine<Vec<u8>>, to: [f32; 3], now: u64) {
    let actor = engine.active.as_mut().unwrap();
    actor.tracking.server_position(
        position(to),
        player_tracking::PositionOrigin::ServerSpawn,
        now - 1,
    );
    let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
    replication::UpdateHeader {
        sequence: actor.latest_owner_sequence + 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 3,
        timestamp_ms: now as u32,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(actor.reservation.player.into(), 16).unwrap();
    for field in 0..22 {
        bits.write(u32::from(field == 5), 1).unwrap();
        if field == 5 {
            position(to).encode(&mut bits).unwrap();
        }
    }
    bits.write(0, 1).unwrap();
    dispatch(engine, &bits.finish(), now).unwrap();
}

fn seat_request(
    engine: &mut Engine<Vec<u8>>,
    seen: &mut Clients,
    (mount, vehicle, seat): (bool, u16, u8),
    now: u64,
) -> Option<String> {
    let mut wire = if mount { 0x0216u16 } else { 0x0217 }
        .to_be_bytes()
        .to_vec();
    for word in [
        0x0100_0000 | u32::from(vehicle),
        seat.into(),
        0x0380_0000 | u32::from(player(engine)),
    ] {
        wire.extend(word.to_be_bytes());
    }
    if !mount {
        wire.extend(90u32.to_be_bytes());
    }
    let before = engine.active.as_ref().unwrap().outbound_sequence;
    let frames = dispatch(engine, &wire, now).unwrap();
    let actor = engine.active.as_ref().unwrap();
    if actor.outbound_sequence > before {
        // As `apply_shared` does, the others are told what the player is told.
        let packet = actor.replication_history.last().unwrap();
        for peer in engine.peers.values_mut() {
            peer.queue_shared(packet.clone());
        }
    }
    seen.read(engine, frames);
    String::from_utf8_lossy(&engine.writer)
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| row["op"] == "event")
        .unwrap()["gameplay_denial"]
        .as_str()
        .map(str::to_owned)
}

/// The active player presses the key for `seat`; the refusal, if any.
pub(crate) fn ask(
    engine: &mut Engine<Vec<u8>>,
    seen: &mut Clients,
    vehicle: u16,
    seat: u8,
    now: u64,
) -> Option<String> {
    seat_request(engine, seen, (true, vehicle, seat), now)
}

pub(crate) fn get_out(
    engine: &mut Engine<Vec<u8>>,
    seen: &mut Clients,
    vehicle: u16,
    seat: u8,
    now: u64,
) -> Option<String> {
    seat_request(engine, seen, (false, vehicle, seat), now)
}

pub(crate) fn in_seat(vehicle_index: u16, seat: u8) -> PassengerSeat {
    PassengerSeat {
        vehicle_index,
        seat,
    }
}

fn seat_bot(engine: &mut Engine<Vec<u8>>, bot: u16, vehicle: u16, seat: u8, shown: Option<u8>) {
    engine
        .seat_bot_in_vehicle(bot, in_seat(vehicle, seat), shown, "test", at(1000), 1)
        .unwrap();
}

/// (held, shown) of a bot aboard.
pub(crate) fn bot_seat(engine: &Engine<Vec<u8>>, bot: u16) -> Option<(u8, u8)> {
    let held = engine.bot_registry.bots.get(&bot)?.seat?;
    Some((held.seat.number(), held.shown().number()))
}

pub(crate) fn own_seat(engine: &Engine<Vec<u8>>) -> Option<u8> {
    let actor = engine.active.as_ref().unwrap();
    actor.ground_seat.map(|seat| seat.seat)
}

fn gun(engine: &Engine<Vec<u8>>, vehicle: u16) -> &hospital_turrets::Runtime {
    let vehicle = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(vehicle)
        .unwrap();
    vehicle.turret.as_ref().unwrap()
}

fn gun_owner_now(engine: &Engine<Vec<u8>>, vehicle: u16) -> u16 {
    let snapshot = engine.ground_turret_snapshot(vehicle).unwrap();
    snapshot.turret_owner.unwrap()
}

pub(crate) fn feet(engine: &Engine<Vec<u8>>, bot: u16) -> CharacterPosition {
    engine.bot_registry.bots[&bot]
        .target
        .runtime
        .unwrap()
        .position
}

/// The server holds nobody but players in `vehicle`, and no grant of a bot's.
fn no_bot_aboard(engine: &Engine<Vec<u8>>, vehicle: u16) {
    assert_eq!(engine.bots_aboard(vehicle).count(), 0);
    assert!(
        engine
            .ground_occupants(vehicle, Count::Everyone)
            .all(|who| !who.bot)
    );
    assert!(engine.bot_driver(vehicle).is_none());
    let player_at_gun = engine
        .ground_occupants(vehicle, Count::PlayersOnly)
        .any(|who| who.seat.number() == GUN);
    if !player_at_gun {
        assert!(!gun(engine, vehicle).has_grant());
        assert_eq!(gun_owner_now(engine, vehicle), NOBODY);
    }
}

#[test]
fn a_bot_takes_the_wheel_the_gun_and_a_passenger_seat_and_leaves_each() {
    for kind in [Escort, Apc] {
        for seat in [WHEEL, GUN, 2] {
            let (mut engine, vehicle, bot) = fixture(kind);
            let (who, mut seen) = (player(&engine), Clients::default());
            let generation = life(&engine, bot);
            seat_bot(&mut engine, bot, vehicle, seat, None);
            assert_eq!(bot_seat(&engine, bot), Some((seat, seat)));
            assert_eq!(
                feet(&engine, bot),
                engine.ground_seat_position(in_seat(vehicle, seat)).unwrap()
            );
            assert_eq!(
                gun(&engine, vehicle).bot_grant(bot, generation),
                seat == GUN
            );
            assert_eq!(
                engine.bot_driver(vehicle),
                (seat == WHEEL).then_some(Crew { bot, generation })
            );
            assert_eq!(shown_state(&engine, bot), (14, [1, vehicle as u8, seat]));
            seen.catch_up(&mut engine);
            assert_eq!(seen[who].seat(bot), Some(seat));
            let gunner = seen[who].guns.get(&vehicle).copied();
            assert_eq!(gunner, (seat == GUN).then_some(bot));
            let row = records(&engine, "bot_seat").pop().unwrap();
            assert_eq!(
                [
                    &row["vehicle_index"],
                    &row["from_seat"],
                    &row["to_seat"],
                    &row["shown_seat"]
                ],
                [&json!(vehicle), &Value::Null, &json!(seat), &json!(seat)]
            );
            assert_eq!(
                (&row["object_index"], &row["generation"]),
                (&json!(bot), &json!(generation))
            );

            let left = engine.bot_leaves_vehicle(bot, "test", at(1100), 1);
            assert_eq!(left, Ok(BotExit::OnFoot), "{kind:?} {seat}");
            assert_eq!(bot_seat(&engine, bot), None);
            no_bot_aboard(&engine, vehicle);
            let stands = feet(&engine, bot);
            assert!((stands.y - FLOOR).abs() < 0.2, "{stands:?}");
            seen.catch_up(&mut engine);
            assert_eq!(
                (seen[who].seat(bot), seen[who].places[&bot]),
                (None, stands)
            );
            assert_eq!(
                seen[who].guns.get(&vehicle).copied(),
                gunner.map(|_| NOBODY)
            );
            let row = records(&engine, "bot_seat").pop().unwrap();
            assert_eq!(
                (&row["from_seat"], &row["to_seat"]),
                (&json!(seat), &Value::Null)
            );
            assert_eq!(row["exit"]["outcome"], "on_foot");
            for step in 0..20 {
                tick(&mut engine, 1150 + 50 * step);
            }
            let bot = &engine.bot_registry.bots[&bot];
            assert!(bot.health > 0);
            assert!(bot.target.runtime.unwrap().physics_motion.unwrap().grounded);
        }
    }
}

#[test]
fn a_driver_shown_in_the_back_keeps_both_seats_and_counts_once() {
    let (mut engine, vehicle, bot) = fixture(Escort);
    let (who, mut seen) = (player(&engine), Clients::default());
    seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
    assert_eq!(bot_seat(&engine, bot), Some((WHEEL, 3)));
    assert_eq!(engine.bot_driver(vehicle).unwrap().bot, bot);
    let rows: Vec<_> = engine
        .ground_occupants(vehicle, Count::Everyone)
        .map(|row| (row.seat.number(), row.unseen))
        .collect();
    assert_eq!(rows, [(3, false), (WHEEL, true)]);
    seen.catch_up(&mut engine);
    assert_eq!(seen[who].seat(bot), Some(3));
    assert_eq!(engine.free_ground_passenger_seat(vehicle), Some(2));
    // One of the two places the Escort has is taken, not both.
    let creation = engine.current_ground_vehicle(vehicle).unwrap();
    assert!(!engine.ground_occupancy_full(&creation, Count::Everyone));
    let mate = another_bot(&mut engine, bot, 2);
    for seat in [WHEEL, 3] {
        assert_eq!(
            engine.seat_bot_in_vehicle(mate, in_seat(vehicle, seat), None, "test", at(1020), 1),
            Err("bot_seat_occupied")
        );
    }
    seat_bot(&mut engine, mate, vehicle, 2, None);
    assert!(engine.ground_occupancy_full(&creation, Count::Everyone));
    assert_eq!(engine.free_ground_passenger_seat(vehicle), None);
    let third = another_bot(&mut engine, bot, 2);
    assert_eq!(
        engine.seat_bot_in_vehicle(third, in_seat(vehicle, GUN), None, "test", at(1030), 1),
        Err("bot_seat_vehicle_full")
    );
    // Shown at the wheel again, it gives the seat in the back up.
    seat_bot(&mut engine, bot, vehicle, WHEEL, None);
    assert_eq!(engine.free_ground_passenger_seat(vehicle), Some(3));
    seen.catch_up(&mut engine);
    assert_eq!(
        (seen[who].seat(bot), seen[who].seat(mate)),
        (Some(WHEEL), Some(2))
    );
}

#[test]
fn the_server_stays_owner_of_a_vehicle_a_bot_drives() {
    for kind in [Escort, Apc] {
        for shown in [None, Some(2)] {
            let (mut engine, vehicle, bot) = fixture(kind);
            let (who, mut seen) = (player(&engine), Clients::default());
            seat_bot(&mut engine, bot, vehicle, WHEEL, shown);
            seen.catch_up(&mut engine);
            assert_eq!(seen[who].wheels[&vehicle], SERVER_OWNER);
            // In every creation batch, and in the packets of every move.
            let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
            for batch in 0..batches {
                let wire = engine.current_ground_batch(batch, 7, 1020).unwrap();
                seen.0
                    .get_mut(&who)
                    .unwrap()
                    .read(&wire, engine.wire_profile);
            }
            assert!(
                seen[who]
                    .wheels
                    .values()
                    .all(|owner| *owner == SERVER_OWNER)
            );
            seat_bot(&mut engine, bot, vehicle, 2, None);
            seen.catch_up(&mut engine);
            engine.bot_leaves_vehicle(bot, "test", at(1100), 1).unwrap();
            seen.catch_up(&mut engine);
            assert_eq!(seen[who].wheels[&vehicle], SERVER_OWNER);
        }
    }
}

#[test]
fn a_seat_a_bot_may_not_have_is_refused_and_nothing_changes() {
    let (mut engine, vehicle, bot) = fixture(Apc);
    let mate = another_bot(&mut engine, bot, 1);
    seat_bot(&mut engine, mate, vehicle, GUN, None);
    let refused = |engine: &mut Engine<Vec<u8>>, seat, shown, code| {
        let before = look(engine, vehicle);
        assert_eq!(
            engine.seat_bot_in_vehicle(bot, seat, shown, "test", at(1010), 1),
            Err(code)
        );
        assert_eq!(look(engine, vehicle), before, "{code}");
    };
    refused(
        &mut engine,
        in_seat(200, 2),
        None,
        "bot_seat_unknown_vehicle",
    );
    refused(&mut engine, in_seat(vehicle, 14), None, "bot_seat_invalid");
    refused(
        &mut engine,
        in_seat(vehicle, GUN),
        None,
        "bot_seat_occupied",
    );
    refused(
        &mut engine,
        in_seat(vehicle, 2),
        Some(3),
        "bot_seat_shown_invalid",
    );
    refused(
        &mut engine,
        in_seat(vehicle, WHEEL),
        Some(GUN),
        "bot_seat_shown_invalid",
    );
    let held = |engine: &mut Engine<Vec<u8>>, change: fn(&mut bot_registry::WorldBot)| {
        change(engine.bot_registry.bots.get_mut(&bot).unwrap());
    };
    held(&mut engine, |bot| bot.target.faction = 0);
    refused(
        &mut engine,
        in_seat(vehicle, 2),
        None,
        "bot_seat_side_mismatch",
    );
    held(&mut engine, |bot| {
        (bot.target.faction, bot.crew_walk) = (1, true)
    });
    refused(&mut engine, in_seat(vehicle, 2), None, "bot_seat_bot_busy");
    held(&mut engine, |bot| {
        (bot.crew_walk, bot.task.operator) = (false, true)
    });
    refused(&mut engine, in_seat(vehicle, 2), None, "bot_seat_bot_busy");
    held(&mut engine, |bot| {
        (bot.health, bot.task.operator) = (0, false)
    });
    refused(&mut engine, in_seat(vehicle, 2), None, "bot_not_alive");
    held(&mut engine, |bot| bot.health = 400);
    seat_bot(&mut engine, bot, vehicle, WHEEL, Some(4));
    refused(
        &mut engine,
        in_seat(vehicle, WHEEL),
        Some(4),
        "bot_seat_already_held",
    );
    refused(
        &mut engine,
        in_seat(vehicle + 1, 2),
        None,
        "bot_seat_in_another_vehicle",
    );
    // Vehicles no client is sent have no seats for bots.
    engine.bot_leaves_vehicle(bot, "test", at(1020), 1).unwrap();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default(),
    ));
    refused(
        &mut engine,
        in_seat(vehicle, 2),
        None,
        "bot_seat_vehicle_not_sent",
    );
}

/// All that a refused or unrecorded change must leave as it was.
fn look(engine: &Engine<Vec<u8>>, vehicle: u16) -> impl PartialEq + std::fmt::Debug + use<> {
    let bots: Vec<_> = engine
        .bot_registry
        .bots
        .iter()
        .map(|(id, bot)| {
            let at = bot.target.runtime.unwrap().physical_position();
            (*id, bot.seat, bot.health, bot.stance, at, bot.yaw)
        })
        .collect();
    let people: Vec<_> = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .map(|actor| (actor.ground_seat, actor.pending_shared.len()))
        .collect();
    (
        bots,
        people,
        gun(engine, vehicle).clone(),
        engine.writer.len(),
    )
}

#[test]
fn a_player_asks_for_the_wheel_and_has_it_in_their_next_update() {
    for (kind, shown, maximum_players) in [
        (Escort, None, 8),
        (Escort, Some(3), 1),
        (Apc, None, 1),
        (Apc, Some(5), 8),
    ] {
        let (mut engine, vehicle, bot) = fixture(kind);
        // A third player watches; the bot has met both.
        ready_on_foot(&mut engine, 7, 30);
        // The order of the updates must not depend on the size of the server.
        engine.maximum_players = maximum_players;
        meet(&mut engine, bot);
        let mut seen = Clients::default();
        let who = if kind == Escort { 3 } else { 0 };
        seat_bot(&mut engine, bot, vehicle, WHEEL, shown);
        focus(&mut engine, who);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        seen.catch_up(&mut engine);
        assert_eq!(seen[who].seat(bot), Some(shown.unwrap_or(WHEEL)));

        assert_eq!(ask(&mut engine, &mut seen, vehicle, WHEEL, 1600), None);
        let back = shown.unwrap_or(2);
        assert_eq!(bot_seat(&engine, bot), Some((back, back)));
        assert_eq!(own_seat(&engine), Some(WHEEL));
        assert_eq!(engine.ground_driver_owner(vehicle), Some(who));
        assert!(engine.bot_driver(vehicle).is_none());
        // The client reads the bot's update before its own grant, so it never
        // shows both at the wheel (`Client::read`).
        seen.catch_up(&mut engine);
        assert_eq!(
            (seen[who].seat(bot), seen[who].seat(who)),
            (Some(back), Some(WHEEL))
        );
        assert_eq!(seen[who].wheels[&vehicle], who);
        seen.catch_up(&mut engine);
        assert_eq!(
            (seen[7].seat(bot), seen[7].seat(who)),
            (Some(back), Some(WHEEL))
        );
        assert_eq!(seen[7].wheels[&vehicle], who);
        let rows = records(&engine, "bot_seat");
        assert_eq!(rows.last().unwrap()["reason"], "player_took_seat");
        assert_eq!(rows.len(), 2);

        // Pressing again is refused as always, and moves nobody.
        focus(&mut engine, who);
        let before = seen.clone();
        let again = ask(&mut engine, &mut seen, vehicle, WHEEL, 1700);
        assert_eq!(again.as_deref(), Some("must_exit_current_seat"));
        seen.catch_up(&mut engine);
        assert_eq!(seen, before);
        assert_eq!(records(&engine, "bot_seat").len(), 2);
        // Its reports now move the vehicle.
        let report = ground_driver_relay(engine.wire_profile, vehicle, 5000, 101 * 32);
        dispatch(&mut engine, &report, 1800).unwrap();
        assert_eq!(
            engine.current_ground_vehicle(vehicle).unwrap().position.x,
            101.
        );
    }
}

#[test]
fn a_player_asks_for_the_gun_and_has_it() {
    for kind in [Escort, Apc] {
        let (mut engine, vehicle, bot) = fixture(kind);
        let (who, mut seen) = (player(&engine), Clients::default());
        seat_bot(&mut engine, bot, vehicle, GUN, None);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        seen.catch_up(&mut engine);
        assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 1600), None);
        seen.catch_up(&mut engine);
        assert_eq!(bot_seat(&engine, bot), Some((2, 2)));
        assert_eq!(
            (seen[who].seat(bot), seen[who].seat(who)),
            (Some(2), Some(GUN))
        );
        assert_eq!(
            (seen[who].guns[&vehicle], gun_owner_now(&engine, vehicle)),
            (who, who)
        );
        assert!(!gun(&engine, vehicle).held_by_bot());
        // From the gun to the wheel, and back past the bot in its old place.
        seat_bot(&mut engine, bot, vehicle, WHEEL, Some(2));
        assert_eq!(ask(&mut engine, &mut seen, vehicle, WHEEL, 1700), None);
        seen.catch_up(&mut engine);
        assert_eq!(
            (seen[who].seat(bot), seen[who].seat(who)),
            (Some(2), Some(WHEEL))
        );
        assert_eq!(
            (seen[who].wheels[&vehicle], seen[who].guns[&vehicle]),
            (who, NOBODY)
        );
    }
}

#[test]
fn a_player_asks_for_the_seat_a_driver_is_only_shown_in() {
    for (kind, elsewhere) in [(Apc, 2), (Escort, 2)] {
        let (mut engine, vehicle, bot) = fixture(kind);
        let (who, mut seen) = (player(&engine), Clients::default());
        seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        seen.catch_up(&mut engine);
        assert_eq!(ask(&mut engine, &mut seen, vehicle, 3, 1600), None);
        seen.catch_up(&mut engine);
        // It drives on, shown in the other seat in the back.
        assert_eq!(bot_seat(&engine, bot), Some((WHEEL, elsewhere)));
        assert_eq!(
            (seen[who].seat(bot), seen[who].seat(who)),
            (Some(elsewhere), Some(3))
        );
        assert_eq!(engine.bot_driver(vehicle).unwrap().bot, bot);
        assert_eq!(
            seen[who]
                .wheels
                .get(&vehicle)
                .copied()
                .unwrap_or(SERVER_OWNER),
            SERVER_OWNER
        );
    }
}

#[test]
fn a_player_who_may_not_have_the_seat_moves_nobody() {
    type Change = fn(&mut Engine<Vec<u8>>, u16);
    let cases: [(&str, Change); 6] = [
        ("passenger_vehicle_side_mismatch", |engine, _| {
            engine
                .active
                .as_mut()
                .unwrap()
                .reservation
                .character
                .faction = 0;
        }),
        ("ground_mount_requires_living_actor", |engine, _| {
            engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
        }),
        // Too far away: the seat is what is asked about first, as ever.
        ("ground_passenger_seat_occupied", |engine, _| {
            walk_to(engine, [118., FLOOR, 118.], 1500);
        }),
        ("must_exit_current_seat", |engine, vehicle| {
            engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle + 1, 2));
        }),
        ("ground_vehicle_creation_required", |engine, _| {
            engine.active.as_mut().unwrap().ground_vehicle_batch = 0;
        }),
        ("ground_vehicle_not_operational", |engine, vehicle| {
            let runtime = engine.ground_runtime.as_mut().unwrap();
            let key = runtime.get(vehicle).unwrap().key;
            runtime.apply_lethal(key, u32::MAX, true).unwrap();
        }),
    ];
    for (code, change) in cases {
        for (seat, shown) in [(WHEEL, None), (WHEEL, Some(9)), (GUN, None)] {
            let (mut engine, vehicle, bot) = fixture(Apc);
            seat_bot(&mut engine, bot, vehicle, seat, shown);
            walk_to(&mut engine, [104., FLOOR, 96.], 1500);
            change(&mut engine, vehicle);
            let before = (bot_seat(&engine, bot), records(&engine, "bot_seat").len());
            let mut seen = Clients::default();
            let denied = ask(&mut engine, &mut seen, vehicle, seat, 1600);
            assert_eq!(denied.as_deref(), Some(code), "{seat} {shown:?}");
            let after = (bot_seat(&engine, bot), records(&engine, "bot_seat").len());
            assert_eq!(after, before, "{code}");
            assert_eq!(gun(&engine, vehicle).held_by_bot(), seat == GUN, "{code}");
        }
    }
}

#[test]
fn a_bot_of_the_owning_squad_keeps_its_seat_from_other_squads() {
    for (seat, shown) in [(WHEEL, None), (WHEEL, Some(9)), (GUN, None), (2, None)] {
        let (mut engine, vehicle, bot) = squad_owned();
        seat_bot(&mut engine, bot, vehicle, seat, shown);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        let mut seen = Clients::default();
        // A held place is held whoever sits in the others.
        for (asked, code) in [
            (seat, "ground_passenger_seat_occupied"),
            (3, "ground_seats_reserved_for_other_squads"),
        ] {
            let denied = ask(&mut engine, &mut seen, vehicle, asked, 1600);
            assert_eq!(denied.as_deref(), Some(code));
            assert_eq!(records(&engine, "bot_seat").len(), 1);
        }
        assert_eq!(bot_seat(&engine, bot), Some((seat, shown.unwrap_or(seat))));
    }
}

/// The APC fixture as the insertion of squad 1 only: its eight places are held
/// for that squad, and the player is of squad 0.
pub(crate) fn squad_owned() -> (Engine<Vec<u8>>, u16, u16) {
    let mut engine =
        crate::spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::
            squad_owned_apc_engine();
    crate::ground_turrets::tests::opt_in(&mut engine, 0);
    ready_on_foot(&mut engine, 0, 10);
    engine.dynamic_body_resources = Some(bodies());
    engine.collision_world = Some(ground(engine.map_name(), 0., &[]));
    let bot = add_bot(&mut engine, 1, 1);
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .target
        .object_index = bot;
    stand(&mut engine, bot, [95., FLOOR, 100.]);
    meet(&mut engine, bot);
    (engine, 0, bot)
}

/// Bots of `bot`'s side, one in each of `seats`.
fn fill(engine: &mut Engine<Vec<u8>>, bot: u16, vehicle: u16, seats: &[u8]) -> Vec<u16> {
    let mut crew = Vec::new();
    for (n, &seat) in seats.iter().enumerate() {
        let next = if n == 0 {
            bot
        } else {
            another_bot(engine, bot, 1)
        };
        seat_bot(engine, next, vehicle, seat, None);
        crew.push(next);
    }
    crew
}

#[test]
fn a_full_vehicle_makes_room_for_a_player_on_foot() {
    // (seats the bots hold, the seat asked for, the seat whose bot gets out)
    let cases: [(VehicleFixture, &[u8], u8, u8); 8] = [
        (Escort, &[WHEEL, 3], 2, 3),
        (Escort, &[GUN, 3], 2, 3),
        (Escort, &[2, 3], 2, 2),
        (Escort, &[2, 3], WHEEL, 3),
        (Escort, &[WHEEL, GUN], 2, GUN),
        (Escort, &[WHEEL, GUN], WHEEL, WHEEL),
        (Escort, &[WHEEL, GUN], GUN, GUN),
        (Apc, &[WHEEL, GUN, 2, 3, 4, 5, 6, 7], GUN, 7),
    ];
    for (kind, held, asked, leaves) in cases {
        let (mut engine, vehicle, bot) = fixture(kind);
        let (who, mut seen) = (player(&engine), Clients::default());
        let crew = fill(&mut engine, bot, vehicle, held);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        seen.catch_up(&mut engine);
        let refusal = ask(&mut engine, &mut seen, vehicle, asked, 1600);
        assert_eq!(refusal, None, "{held:?} {asked}");
        assert_eq!(own_seat(&engine), Some(asked));
        for (&bot, &seat) in crew.iter().zip(held) {
            let now = bot_seat(&engine, bot).map(|(held, _)| held);
            // Whoever was where the player sits now, and is still aboard, is
            // in another seat.
            match (seat == leaves, seat == asked) {
                (true, _) => assert_eq!(now, None, "{held:?} {asked}"),
                (false, true) => assert!(now.is_some_and(|now| now != seat)),
                (false, false) => assert_eq!(now, Some(seat), "{held:?} {asked}"),
            }
            assert!(engine.bot_registry.bots[&bot].health > 0);
        }
        seen.catch_up(&mut engine);
        assert_eq!(seen[who].seat(who), Some(asked));
        let creation = engine.current_ground_vehicle(vehicle).unwrap();
        assert!(engine.ground_occupancy_full(&creation, Count::Everyone));
    }

    // The driver goes last: when only it is left beside a player.
    let (mut engine, vehicle, bot) = fixture(Escort);
    let mut seen = Clients::default();
    seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
    walk_to(&mut engine, [104., FLOOR, 96.], 1500);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, 1600), None);
    ready_on_foot(&mut engine, 7, 1610);
    meet(&mut engine, bot);
    walk_to(&mut engine, [104., FLOOR, 104.], 1700);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 3, 1800), None);
    seen.catch_up(&mut engine);
    no_bot_aboard(&engine, vehicle);
    assert_eq!((seen[3].seat(3), seen[3].seat(7)), (Some(2), Some(3)));
    assert_eq!((seen[7].seat(7), seen[7].seat(bot)), (Some(3), None));
}

/// The player is there all the time, or its client is on its deploy screen
/// until the life is due, and a bot gets out for the player, or before.
#[test]
fn a_full_vehicle_makes_room_for_a_player_who_spawns_in_it() {
    use crate::spawn_progression::tests::ground_vehicle_runtime::spawn_apc;
    // (the bots' seats, the seat whose bot gets out, the seat the life gets)
    let cases: [(&[u8], u8, u8); 3] = [
        (&[2, 3, 4, 5, 6, 7, 8, 9], 9, 9),
        (&[WHEEL, GUN, 2, 3, 4, 5, 6, 7], 7, 9),
        (&[WHEEL, GUN, 2, 3, 4, 5, 6, 9], 9, 9),
    ];
    let away = [(false, false), (true, false), (true, true)];
    for ((held, leaves, given), (away, before)) in cases
        .into_iter()
        .flat_map(|case| away.map(|away| (case, away)))
    {
        let (mut engine, vehicle, bot) = fixture(Apc);
        // The player's first life ends; the next is to start in the same APC.
        spawn_apc(&mut engine, 1, 1, vehicle, 100);
        assert_eq!(own_seat(&engine), Some(9));
        let mut seen = Clients::default();
        meet(&mut engine, bot);
        let actor = engine.active.as_mut().unwrap();
        actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
        actor.ground_seat = None;
        actor.objective_delta = Some(Vec::new());
        actor.objective_assigned = true;
        actor.objective_needs_clear = false;
        let crew = fill(&mut engine, bot, vehicle, held);
        seen.catch_up(&mut engine);
        if away {
            let id = engine.active.as_ref().unwrap().reservation.id.clone();
            to_deploy_screen(engine.active.as_mut().unwrap());
            // As the world's next tick does.
            engine.bot_registry.known_for_test(&id).clear();
        }
        if before {
            let leaver = held.iter().position(|seat| *seat == leaves).unwrap();
            engine
                .bot_leaves_vehicle(crew[leaver], "test", at(4000), 1)
                .unwrap();
        }
        let actor = engine.active.as_mut().unwrap();
        actor.ready_for_updates = true;
        actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
            spawn_point_index: vehicle,
        });
        // Not before the wave.
        actor.pending_spawn_deadline = Some(at(5000));
        update(&mut engine, 4900);
        // Nothing else holds the new life back: only the bot's way out does.
        engine.active.as_mut().unwrap().ordered_health_pending = false;
        let aboard = held.len() - usize::from(before);
        assert_eq!(engine.bots_aboard(vehicle).count(), aboard);
        let frames = update(&mut engine, 5000);
        assert!(engine.active.as_ref().unwrap().life.is_alive());
        assert_eq!(own_seat(&engine), Some(given));
        seen.read(&mut engine, frames);
        seen.catch_up(&mut engine);
        assert_eq!(seen[1].seat(1), Some(given));
        assert_eq!(engine.bots_aboard(vehicle).count(), held.len() - 1);
        for (&bot, &seat) in crew.iter().zip(held) {
            let now = (seat != leaves).then_some((seat, seat));
            assert_eq!(bot_seat(&engine, bot), now, "{held:?}");
            assert_eq!(seen[1].seat(bot), now.map(|(_, shown)| shown));
        }
    }
}

#[test]
fn a_vehicle_full_of_players_refuses_as_today() {
    for with_bot in [false, true] {
        let (mut engine, vehicle, bot) = fixture(Escort);
        let mut seen = Clients::default();
        for (n, seat) in [2u8, 3].into_iter().enumerate() {
            ready_on_foot(&mut engine, 7 + n as u16, 100);
            engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, seat));
        }
        // More than the rules allow, as a check that nobody is moved then.
        if with_bot {
            let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
            held.seat = Some(BotSeat::at(
                SeatIdentity::Ground(in_seat(vehicle, WHEEL)),
                at(1),
            ));
        }
        focus(&mut engine, 3);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        for (seat, code) in [
            (
                WHEEL,
                if with_bot {
                    "ground_passenger_seat_occupied"
                } else {
                    "ground_passenger_seats_full"
                },
            ),
            (GUN, "ground_passenger_seats_full"),
            (2, "ground_passenger_seat_occupied"),
        ] {
            let refusal = ask(&mut engine, &mut seen, vehicle, seat, 1600);
            assert_eq!(refusal.as_deref(), Some(code));
        }
        assert_eq!(bot_seat(&engine, bot).is_some(), with_bot);
        assert!(records(&engine, "bot_seat").is_empty());
    }
}

/// Where a vehicle can stand, and what is round it: flat, turned, on a slope,
/// and with walls close by on the side of its exit point.
type Place = (&'static str, [f32; 4], f64, Vec<([f64; 3], [f64; 3])>);

fn places() -> Vec<Place> {
    let up = [0., 1., 0.];
    vec![
        ("flat", turned(up, 0.), 0., vec![]),
        ("turned", turned(up, 90.), 0., vec![]),
        ("turned oddly", turned(up, 217.), 0., vec![]),
        // Nose up along +x on a slope of 15 degrees.
        ("slope", turned([0., 0., 1.], 15.), 0.268, vec![]),
        (
            "wall beside the exit",
            turned(up, 0.),
            0.,
            vec![([101.6, 2., 90.], [101.9, 6., 110.])],
        ),
        (
            "gateway",
            turned(up, 90.),
            0.,
            vec![
                ([90., 2., 97.8], [110., 6., 98.1]),
                ([90., 2., 101.9], [110., 6., 102.2]),
            ],
        ),
    ]
}

/// `feet` stand on the ground of `engine` beside (not in, not under) a vehicle
/// at `vehicle`, with a clear line to it and no wall in the body.
fn stands_beside(engine: &Engine<Vec<u8>>, feet: CharacterPosition, vehicle: [f32; 3]) {
    let world = engine.collision_world.as_ref().unwrap();
    let mut budget = 1_000_000;
    let [x, y, z] = [feet.x, feet.y, feet.z].map(f64::from);
    let floor = world
        .raycast_segment_bounded([x, y + 0.5, z], [x, y - 0.5, z], &mut budget)
        .unwrap()
        .nearest
        .expect("a floor under the feet");
    assert!((0. ..=0.35).contains(&(y - floor.position[1])), "{feet:?}");
    let chest = [x, y + 1.1, z];
    let half = [0.3, 0.7, 0.3];
    let hit = world.sweep_aabb(chest, chest, half, &mut budget).unwrap();
    assert!(hit.is_none(), "in a wall at {feet:?}");
    let [cx, cy, cz] = vehicle.map(f64::from);
    let way = world
        .raycast_segment_bounded([cx, cy + 0.5, cz], chest, &mut budget)
        .unwrap();
    assert!(way.nearest.is_none(), "behind a wall at {feet:?}");
    assert!((x - cx).hypot(z - cz) < 8., "{feet:?}");
}

#[test]
fn a_player_always_gets_out_beside_a_bot_driver() {
    for kind in [Escort, Apc] {
        for (name, rotation, slope, boxes) in places() {
            for (seat, moved) in [(2, 0.), (2, 0.5), (GUN, 0.5)] {
                let (mut engine, vehicle, bot) = fixture(kind);
                let mut seen = Clients::default();
                let who = player(&engine);
                engine.collision_world = Some(ground(engine.map_name(), slope, &boxes));
                put_vehicle(&mut engine, vehicle, [100., 3., 100.], rotation);
                seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
                walk_to(&mut engine, [104., FLOOR, 96.], 1500);
                assert_eq!(ask(&mut engine, &mut seen, vehicle, seat, 1600), None);
                // The vehicle drives on in small steps, past any walls; the key
                // is pressed half a metre after the last one.
                let along: [f32; 2] = if name == "wall beside the exit" {
                    [0., 1.]
                } else {
                    [1., 0.]
                };
                let mut at_now = [100., 3., 100.];
                for _ in 0..if moved > 0. { 4 } else { 0 } {
                    at_now[0] += along[0] * moved;
                    at_now[1] += along[0] * moved * slope as f32;
                    at_now[2] += along[1] * moved;
                    put_vehicle(&mut engine, vehicle, at_now, rotation);
                    engine.carry_occupants(vehicle, at(1700)).unwrap();
                }
                let refusal = get_out(&mut engine, &mut seen, vehicle, seat, 4000);
                assert_eq!(refusal, None, "{kind:?} {name} {seat} {moved}");
                assert_eq!(own_seat(&engine), None);
                seen.catch_up(&mut engine);
                let actor = engine.active.as_ref().unwrap();
                let feet = actor.tracking.sample.unwrap().position;
                assert_eq!((seen[who].seat(who), seen[who].places[&who]), (None, feet));
                stands_beside(&engine, feet, at_now);
                assert_eq!(bot_seat(&engine, bot), Some((WHEEL, 3)));
                assert_eq!(gun_owner_now(&engine, vehicle), NOBODY);
            }
        }
    }
}

#[test]
fn a_bot_gets_out_on_the_ground_beside_its_vehicle_wherever_that_stands() {
    for kind in [Escort, Apc] {
        for (name, rotation, slope, boxes) in places() {
            let (mut engine, vehicle, bot) = fixture(kind);
            engine.collision_world = Some(ground(engine.map_name(), slope, &boxes));
            put_vehicle(&mut engine, vehicle, [100., 3., 100.], rotation);
            // As many as fit, each clear of the ones already out.
            let seats: &[u8] = if kind == Escort {
                &[WHEEL, 3]
            } else {
                &[WHEEL, GUN, 2, 3, 4]
            };
            let crew = fill(&mut engine, bot, vehicle, seats);
            for &bot in &crew {
                let left = engine.bot_leaves_vehicle(bot, "test", at(1100), 1);
                assert_eq!(left, Ok(BotExit::OnFoot), "{kind:?} {name}");
                stands_beside(&engine, feet(&engine, bot), [100., 3., 100.]);
            }
            for (n, one) in crew.iter().enumerate() {
                for other in &crew[n + 1..] {
                    let (a, b) = (feet(&engine, *one), feet(&engine, *other));
                    assert!(!ground_exits::overlaps(a, b), "{name}: {a:?} {b:?}");
                }
            }
        }
    }
}

#[test]
fn a_bot_without_a_clear_exit_comes_back_with_the_wave() {
    for seat in [WHEEL, GUN, 2] {
        let (mut engine, vehicle, bot) = fixture(Apc);
        let (who, mut seen) = (player(&engine), Clients::default());
        seat_bot(&mut engine, bot, vehicle, seat, None);
        no_room(&mut engine);
        assert_eq!(
            engine.bot_leaves_vehicle(bot, "test", at(1100), 1),
            Ok(BotExit::Removed)
        );
        let removed = &engine.bot_registry.bots[&bot];
        assert_eq!((removed.health, removed.seat), (0, None));
        assert!(removed.downed.is_none());
        no_bot_aboard(&engine, vehicle);
        // The client is shown it outside the vehicle, dead, and the gun free.
        seen.catch_up(&mut engine);
        assert_eq!(seen[who].seat(bot), None);
        assert!(seen[who].places.contains_key(&bot));
        assert_eq!(
            seen[who].guns.get(&vehicle).copied(),
            (seat == GUN).then_some(NOBODY)
        );
        let row = records(&engine, "bot_seat").pop().unwrap();
        assert_eq!(row["exit"]["outcome"], "removed");
        // Nobody is credited, and it is due again.
        let bot_now = &engine.bot_registry.bots[&bot];
        assert_eq!(bot_now.firearm_kd.deaths, 0);
        assert!(
            engine
                .due_bot_respawn(bot, at(1500), [1000, 1000])
                .unwrap()
                .is_none()
        );
        assert!(
            engine
                .due_bot_respawn(bot, at(60_000), [1000, 1000])
                .unwrap()
                .is_some()
        );
        // A player's request does the same rather than fail.
        let (mut engine, vehicle, bot) = fixture(Escort);
        fill(&mut engine, bot, vehicle, &[WHEEL, GUN]);
        no_room(&mut engine);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        assert_eq!(ask(&mut engine, &mut seen, vehicle, WHEEL, 1600), None);
        assert_eq!(engine.bot_registry.bots[&bot].health, 0);
        assert_eq!(own_seat(&engine), Some(WHEEL));
    }
}

#[test]
fn a_dead_or_retired_bot_frees_the_wheel_the_gun_and_the_shown_seat() {
    for retired in [false, true] {
        for (seat, shown) in [(WHEEL, None), (WHEEL, Some(3)), (GUN, None), (2, None)] {
            let (mut engine, vehicle, bot) = fixture(Escort);
            let (who, mut seen) = (player(&engine), Clients::default());
            seat_bot(&mut engine, bot, vehicle, seat, shown);
            seen.catch_up(&mut engine);
            let generation = life(&engine, bot);
            if retired {
                engine.retire_bot_for_human(bot, at(2000), 1).unwrap();
                assert!(!engine.bot_registry.bots.contains_key(&bot));
            } else {
                let dead = replication::CharacterDamage {
                    health_quarter_points: 0,
                    ..bot_registry::initial_damage()
                };
                engine
                    .apply_bot_damage(bot, generation, dead, at(1100))
                    .unwrap();
                assert_eq!(bot_seat(&engine, bot), None);
            }
            no_bot_aboard(&engine, vehicle);
            assert_eq!(engine.free_ground_passenger_seat(vehicle), Some(2));
            seen.catch_up(&mut engine);
            assert_eq!(
                seen[who].guns.get(&vehicle).copied(),
                (seat == GUN).then_some(NOBODY)
            );
            // Dead or gone, it is shown in no seat.
            let shows = seen[who].seats.get(&bot).copied();
            assert_eq!(shows, (!retired).then_some(None));
            // The place it had is a player's for the asking.
            walk_to(&mut engine, [104., FLOOR, 96.], 2500);
            for seat in [seat, shown.unwrap_or(seat)] {
                if own_seat(&engine) != Some(seat) {
                    assert_eq!(ask(&mut engine, &mut seen, vehicle, seat, 2600), None);
                }
            }
            if retired {
                continue;
            }
            // Its next life starts on foot.
            engine.active.as_mut().unwrap().pending_shared.clear();
            for ms in (3000..90_000).step_by(1000) {
                tick(&mut engine, ms);
            }
            let reborn = &engine.bot_registry.bots[&bot];
            assert!(reborn.health > 0 && life(&engine, bot) > generation);
            assert_eq!(reborn.seat, None);
        }
    }
}

#[test]
fn a_client_that_joins_late_sees_the_shown_seat_the_gun_and_the_present_pose() {
    for kind in [Escort, Apc] {
        let (mut engine, vehicle, bot) = fixture(kind);
        let gunner = another_bot(&mut engine, bot, 1);
        seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
        seat_bot(&mut engine, gunner, vehicle, GUN, None);
        put_vehicle(
            &mut engine,
            vehicle,
            [110., 3., 104.],
            turned([0., 1., 0.], 40.),
        );
        engine.carry_occupants(vehicle, at(1500)).unwrap();

        let mut seen = Clients::default();
        crate::spawn_progression::tests::reserve_faction(&mut engine, 9, 1);
        crate::spawn_progression::tests::ready(engine.active.as_mut().unwrap());
        adopt_population(&mut engine, 8);
        issue_kits(&mut engine);
        let batches = engine.ground_vehicles.as_ref().unwrap().batch_count() as u64;
        for step in 0..batches + 1 {
            let frames = update(&mut engine, 2000 + step);
            seen.read(&mut engine, frames);
        }
        for step in 0..20 {
            tick(&mut engine, 2100 + 50 * step);
            seen.catch_up(&mut engine);
        }
        let late = &seen[9];
        assert_eq!(
            (late.seat(bot), late.seat(gunner)),
            (Some(3), Some(GUN)),
            "{kind:?}"
        );
        assert_eq!(late.guns[&vehicle], gunner);
        assert_eq!(late.wheels[&vehicle], SERVER_OWNER);
        let shown = late.vehicles[&vehicle];
        assert_eq!((shown.x, shown.y, shown.z), (110., 3., 104.));
        // And what it asks for, it gets.
        engine.active.as_mut().unwrap().life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
        walk_to(&mut engine, [112., FLOOR, 100.], 4000);
        assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 4100), None);
        seen.catch_up(&mut engine);
        assert_eq!((seen[9].seat(9), seen[9].guns[&vehicle]), (Some(GUN), 9));
    }
}

fn dies(engine: &mut Engine<Vec<u8>>, bot: u16, now: u64) {
    let generation = life(engine, bot);
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    engine
        .apply_bot_damage(bot, generation, dead, at(now))
        .unwrap();
}

/// Where a client shows `bot`: None if it has no such character.
fn shown(client: &Client, bot: u16) -> Option<Option<u8>> {
    let seat = client.seats.get(&bot)?;
    Some(seat.map(|(_, seat)| seat))
}

/// The player's client is on its deploy screen while a bot gives up its seat,
/// and another player takes that seat.
#[test]
fn a_client_back_from_its_deploy_screen_never_sees_two_in_a_seat() {
    const OTHER: u16 = 9;
    type Change = fn(&mut Engine<Vec<u8>>, u16, u16);
    let changes: [(&str, Change); 6] = [
        ("is shown elsewhere", |engine, bot, vehicle| {
            seat_bot(engine, bot, vehicle, WHEEL, Some(3));
        }),
        ("changes seat", |engine, bot, vehicle| {
            let gunner = bot_seat(engine, bot) == Some((GUN, GUN));
            seat_bot(engine, bot, vehicle, if gunner { 3 } else { GUN }, None);
        }),
        ("gets out", |engine, bot, _| {
            engine.bot_leaves_vehicle(bot, "test", at(1010), 1).unwrap();
        }),
        ("is removed", |engine, bot, _| {
            let open = engine.collision_world.take();
            no_room(engine);
            engine.bot_leaves_vehicle(bot, "test", at(1010), 1).unwrap();
            engine.collision_world = open;
        }),
        ("dies", |engine, bot, _| dies(engine, bot, 1010)),
        ("is replaced", |engine, bot, _| {
            engine.retire_bot_for_human(bot, at(1010), 1).unwrap();
        }),
    ];
    for kind in [Escort, Apc] {
        for (name, change) in changes {
            for seat in [WHEEL, GUN, 2] {
                let (mut engine, vehicle, bot) = fixture(kind);
                let own = player(&engine);
                ready_on_foot(&mut engine, OTHER, 11);
                meet(&mut engine, bot);
                adopt_population(&mut engine, 8);
                issue_kits(&mut engine);
                let mut seen = Clients::default();
                seat_bot(&mut engine, bot, vehicle, seat, None);
                seen.catch_up(&mut engine);
                assert_eq!(shown(&seen[own], bot), Some(Some(seat)));

                focus(&mut engine, own);
                to_deploy_screen(engine.active.as_mut().unwrap());
                change(&mut engine, bot, vehicle);
                focus(&mut engine, OTHER);
                walk_to(&mut engine, [104., FLOOR, 96.], 1500);
                let refused = ask(&mut engine, &mut seen, vehicle, seat, 1600);
                assert_eq!(refused, None, "{kind:?}: {name} {seat}");
                seen.catch_up(&mut engine);

                // It reads what waited before the world's next tick, and after.
                focus(&mut engine, own);
                from_deploy_screen(engine.active.as_mut().unwrap());
                for step in 0..5 {
                    seen.catch_up(&mut engine);
                    let client = &seen[own];
                    assert_eq!(client.seat(OTHER), Some(seat));
                    let there = engine.bot_registry.bots.contains_key(&bot);
                    let now = bot_seat(&engine, bot).map(|(_, shown)| shown);
                    assert_eq!(shown(client, bot), there.then_some(now), "{name} {seat}");
                    if let Some(gunner) = client.guns.get(&vehicle) {
                        assert_eq!(*gunner, gun_owner_now(&engine, vehicle));
                    }
                    tick(&mut engine, 1700 + 50 * step);
                }
            }
        }
    }
}

/// More changes of seat than wait for a client: it is told that the bot has
/// gone, and later whose the gun is.
#[test]
fn a_client_that_stays_away_from_a_vehicle_is_told_whose_its_gun_is_in_the_end() {
    let (mut engine, vehicle, bot) = fixture(Escort);
    issue_kits(&mut engine);
    let own = player(&engine);
    let mut seen = Clients::default();
    seat_bot(&mut engine, bot, vehicle, GUN, None);
    seen.catch_up(&mut engine);
    to_deploy_screen(engine.active.as_mut().unwrap());
    for step in 0..601 {
        let seat = if step % 2 == 0 { 2 } else { 3 };
        seat_bot(&mut engine, bot, vehicle, seat, None);
    }
    let waiting = engine.active.as_ref().unwrap().pending_shared.len();
    assert!(waiting < 300, "{waiting}");
    // The bot and the gun are both free, and then another has it.
    engine.bot_leaves_vehicle(bot, "test", at(1010), 1).unwrap();
    seat_bot(&mut engine, bot, vehicle, GUN, None);
    let actor = engine.active.as_mut().unwrap();
    assert!(!actor.replication_backlogged);
    from_deploy_screen(actor);
    seen.read(&mut engine, Vec::new());
    for step in 0..5 {
        tick(&mut engine, 1100 + 50 * step);
        seen.catch_up(&mut engine);
    }
    assert_eq!(shown(&seen[own], bot), Some(Some(GUN)));
    assert_eq!(seen[own].guns[&vehicle], bot);
}

/// A client that is still being sent the vehicles creates them as they are then,
/// and reads what waited for it afterwards. A player's change of the gun waits
/// there, so a bot's after it has to as well.
#[test]
fn a_client_still_loading_the_vehicles_ends_with_the_guns_owner() {
    const LOADING: u16 = 9;
    for kind in [Escort, Apc] {
        for stays in [true, false] {
            let (mut engine, vehicle, bot) = fixture(kind);
            let own = player(&engine);
            let mut seen = Clients::default();
            ready_on_foot(&mut engine, LOADING, 11);
            issue_kits(&mut engine);
            adopt_population(&mut engine, 8);
            focus(&mut engine, own);
            seen.catch_up(&mut engine);
            let loading = engine.peers.values_mut().next().unwrap();
            let batches = std::mem::take(&mut loading.ground_vehicle_batch);
            assert!(batches > 0);
            walk_to(&mut engine, [104., FLOOR, 96.], 1500);
            assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 1600), None);
            assert_eq!(get_out(&mut engine, &mut seen, vehicle, GUN, 1700), None);
            seat_bot(&mut engine, bot, vehicle, GUN, None);
            if !stays {
                engine.bot_leaves_vehicle(bot, "test", at(1800), 1).unwrap();
            }
            // It creates the vehicles.
            let owner = gun_owner_now(&engine, vehicle);
            assert_eq!(owner, if stays { bot } else { NOBODY });
            let loading = engine.peers.values_mut().next().unwrap();
            loading.ground_vehicle_batch = batches;
            seen.0
                .entry(LOADING)
                .or_default()
                .guns
                .insert(vehicle, owner);
            for step in 0..3 {
                seen.catch_up(&mut engine);
                assert_eq!(gun_owner_now(&engine, vehicle), owner);
                assert_eq!(seen[LOADING].guns[&vehicle], owner, "{kind:?} {stays}");
                tick(&mut engine, 1900 + 50 * step);
            }
        }
    }
}

/// Players and bots take, change and leave seats at random, bots die, are
/// replaced and come back, and clients come and go from their deploy screens,
/// reading a little now and then. No client ever reads of two in one seat, none
/// is disconnected, and in the end each shows what the server holds.
#[test]
fn random_games_with_deploy_screens_never_show_two_in_a_seat() {
    let (mut boarded, mut returns, mut taken) = (0, 0, 0);
    for seed in 1..=8u64 {
        let kind = if seed % 2 == 0 { Apc } else { Escort };
        let (mut engine, vehicle, bot) = fixture(kind);
        let own = player(&engine);
        for other in [30, 31] {
            ready_on_foot(&mut engine, other, 11);
        }
        let people = [own, 30, 31];
        meet(&mut engine, bot);
        let mut crew = vec![bot];
        for squad in [1, 2, 3] {
            crew.push(another_bot(&mut engine, bot, squad));
        }
        adopt_population(&mut engine, 16);
        issue_kits(&mut engine);
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut next = |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % n
        };
        let mut seen = Clients::default();
        let mut now = 1000;
        for _ in 0..600 {
            now += 20 + next(300);
            let who = people[next(3) as usize];
            focus(&mut engine, who);
            let there = engine.active.as_ref().unwrap().ready_for_updates;
            let seat = next(5) as u8;
            let bot = crew[next(4) as usize];
            let living = engine.bot_registry.bots[&bot].health > 0;
            match next(12) {
                0 | 1 if there => {
                    if own_seat(&engine).is_none() {
                        walk_to(&mut engine, [104., FLOOR, 96.], now);
                    }
                    let before = engine.bots_aboard(vehicle).count();
                    if ask(&mut engine, &mut seen, vehicle, seat, now).is_none() {
                        taken += before - engine.bots_aboard(vehicle).count();
                    }
                }
                2 if there => {
                    if let Some(seat) = own_seat(&engine) {
                        get_out(&mut engine, &mut seen, vehicle, seat, now);
                    }
                }
                3 | 4 if own_seat(&engine).is_none() => {
                    let actor = engine.active.as_mut().unwrap();
                    if there {
                        to_deploy_screen(actor);
                    } else {
                        from_deploy_screen(actor);
                    }
                    returns += usize::from(!there);
                }
                5..=7 if living => {
                    let shown = (seat == WHEEL && next(2) == 0).then_some(3);
                    let place = in_seat(vehicle, seat);
                    let done = engine.seat_bot_in_vehicle(bot, place, shown, "test", at(now), 1);
                    boarded += usize::from(done.is_ok());
                }
                8 if engine.bot_registry.bots[&bot].seat.is_some() => {
                    engine.bot_leaves_vehicle(bot, "test", at(now), 1).unwrap();
                }
                9 if living && next(2) == 0 => dies(&mut engine, bot, now),
                10 if next(2) == 0 => {
                    // Another bot gets its place, and its index.
                    let mut other = engine.bot_registry.bots[&bot].clone();
                    engine.retire_bot_for_human(bot, at(now), 1).unwrap();
                    other.target.runtime.as_mut().unwrap().generation += 1;
                    other.seat = None;
                    engine.bot_registry.bots.insert(bot, other);
                    stand(&mut engine, bot, [95., FLOOR, 85. + f32::from(bot % 16)]);
                }
                11 => {
                    seen.read(&mut engine, Vec::new());
                }
                _ => {
                    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
                        actor.last_event = at(now);
                    }
                    tick(&mut engine, now);
                }
            }
        }
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            assert!(!actor.replication_backlogged);
            from_deploy_screen(actor);
            actor.last_event = at(now);
        }
        for step in 1..20 {
            tick(&mut engine, now + 50 * step);
            seen.catch_up(&mut engine);
        }
        for who in people {
            focus(&mut engine, who);
            let client = &seen[who];
            for bot in engine.bot_registry.bots.keys() {
                let now = bot_seat(&engine, *bot).map(|(_, shown)| shown);
                assert_eq!(shown(client, *bot), Some(now), "{kind:?} {seed}: {bot}");
            }
            assert_eq!(client.seat(who), own_seat(&engine));
            let gunner = client.guns.get(&vehicle).copied().unwrap_or(NOBODY);
            assert_eq!(gunner, gun_owner_now(&engine, vehicle));
        }
    }
    assert!(
        boarded > 160 && returns > 160 && taken > 16,
        "{boarded} {returns} {taken}"
    );
}

#[test]
fn a_client_that_has_not_met_the_bot_is_told_only_whose_gun_it_is() {
    let (mut engine, vehicle, bot) = fixture(Apc);
    let id = engine.active.as_ref().unwrap().reservation.id.clone();
    engine.bot_registry.known_for_test(&id).clear();
    engine.active.as_mut().unwrap().created_bots = Default::default();
    let mut seen = Clients::default();
    for (seat, owner) in [(GUN, bot), (2, NOBODY), (GUN, bot)] {
        seat_bot(&mut engine, bot, vehicle, seat, None);
        seen.catch_up(&mut engine);
        assert_eq!(seen[0].guns[&vehicle], owner);
    }
    engine.bot_leaves_vehicle(bot, "test", at(1100), 1).unwrap();
    seen.catch_up(&mut engine);
    assert_eq!((seen[0].guns[&vehicle], seen[0].seats.len()), (NOBODY, 0));
    // One that is still being sent the vehicles reads it once it has them.
    let batches = std::mem::take(&mut engine.active.as_mut().unwrap().ground_vehicle_batch);
    seat_bot(&mut engine, bot, vehicle, GUN, None);
    seen.catch_up(&mut engine);
    assert_eq!(seen[0].guns[&vehicle], NOBODY);
    engine.active.as_mut().unwrap().ground_vehicle_batch = batches;
    seen.catch_up(&mut engine);
    assert_eq!((seen[0].guns[&vehicle], seen[0].seats.len()), (bot, 0));
}

#[test]
fn everyone_aboard_moves_with_the_vehicle_and_does_not_fall() {
    for (kind, own) in [(Escort, 2), (Escort, GUN), (Apc, 2), (Apc, GUN)] {
        let (mut engine, vehicle, bot) = fixture(kind);
        let mut seen = Clients::default();
        seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        assert_eq!(ask(&mut engine, &mut seen, vehicle, own, 1600), None);
        let health = engine.bot_registry.bots[&bot].health;
        let since = engine.bot_registry.bots[&bot].seat.unwrap().since;
        // Down a hill of 12 m, high above the fixture's floor.
        for step in 0..=60u16 {
            let (along, now) = (f32::from(step), 1700 + 50 * u64::from(step));
            let here = [90. + along / 4., 20. - along / 5., 100.];
            put_vehicle(&mut engine, vehicle, here, turned([0., 0., 1.], -40.));
            engine.carry_occupants(vehicle, at(now)).unwrap();
            tick(&mut engine, now);
            let place = engine
                .ground_seat_position(in_seat(vehicle, WHEEL))
                .unwrap();
            assert_eq!(feet(&engine, bot), place);
            // The server keeps the gunner's place; in the back the client's
            // own reports count, as with a player at the wheel.
            let actor = engine.active.as_ref().unwrap();
            let sample = actor.tracking.sample.unwrap();
            if own == GUN {
                let place = engine.ground_seat_position(in_seat(vehicle, GUN)).unwrap();
                assert_eq!(sample.position, place);
            } else {
                assert_eq!(sample.position, position([104., FLOOR, 96.]));
            }
            assert!(actor.life.damage_health().unwrap().1 == 400);
            // Any fall would be measured from here, not from where it got in.
            let mut falls = fall_damage::Tracker::default();
            let own = engine.ground_seat_position(in_seat(vehicle, own)).unwrap();
            let floor = actor.tracking.accepted_position_sequence;
            let CharacterLife::Alive { generation, .. } = actor.life else {
                panic!("{:?}", actor.life);
            };
            falls.reset(generation, floor, own.y).unwrap();
            assert_eq!(format!("{:?}", actor.fall_tracker), format!("{falls:?}"));
        }
        let held = &engine.bot_registry.bots[&bot];
        assert_eq!((held.health, held.seat.unwrap().since), (health, since));

        // A player at the wheel takes the bots along with its own reports.
        put_vehicle(
            &mut engine,
            vehicle,
            [100., 3., 100.],
            turned([0., 1., 0.], 0.),
        );
        engine.carry_occupants(vehicle, at(5000)).unwrap();
        assert_eq!(ask(&mut engine, &mut seen, vehicle, WHEEL, 5100), None);
        let report = ground_driver_relay(engine.wire_profile, vehicle, 5000, 101 * 32);
        dispatch(&mut engine, &report, 5200).unwrap();
        assert_eq!(
            engine.current_ground_vehicle(vehicle).unwrap().position.x,
            101.
        );
        assert_eq!(bot_seat(&engine, bot), Some((3, 3)));
        assert_eq!(feet(&engine, bot).x, 101.);
        assert_eq!(
            engine.bot_leaves_vehicle(bot, "test", at(5300), 1),
            Ok(BotExit::OnFoot)
        );
        stands_beside(&engine, feet(&engine, bot), [101., 3., 100.]);
    }
}

/// The gun stands a little off the vehicle's middle. At the edge of the world
/// that is outside of what a position can say, and nobody's tick fails for it.
#[test]
fn a_gunner_at_the_edge_of_the_world_stays_in_it() {
    let edges = [0.1, 2047.9];
    let inside = |place: CharacterPosition| {
        place.validate().unwrap();
        assert!((0. ..2048.).contains(&place.x) && (0. ..2048.).contains(&place.z));
    };
    for (kind, bots) in [(Escort, true), (Apc, true), (Escort, false), (Apc, false)] {
        let (mut engine, vehicle, bot) = fixture(kind);
        let mut seen = Clients::default();
        if bots {
            seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
        }
        assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 1600), None);
        engine.world_tick_enabled = true;
        let mut now = 1700;
        for (x, z) in edges.into_iter().flat_map(|x| edges.map(|z| (x, z))) {
            for degrees in (0..360u16).step_by(15) {
                let turn = turned([0., 1., 0.], degrees.into());
                put_vehicle(&mut engine, vehicle, [x, 3., z], turn);
                now += 50;
                if bots {
                    engine.carry_occupants(vehicle, at(now)).unwrap();
                }
                engine.active.as_mut().unwrap().last_event = at(now);
                let done = engine.tick_world(at(now), 1, format!("synthetic-{now}"));
                assert!(
                    done.ok,
                    "{kind:?} {bots} {x} {z} {degrees}: {:?}",
                    done.error
                );
                engine.dynamic_collision_snapshot(u32::MAX).unwrap();
                inside(engine.ground_seat_position(in_seat(vehicle, GUN)).unwrap());
                // Its doors reach over the edge too. Those who have it are told
                // where it is, and those who join now.
                let runtime = engine.ground_runtime.as_ref().unwrap();
                let moved = [(vehicle, 1 << 25 | 1 << 26)].into();
                engine
                    .encode_ground_changes(runtime, &moved, at(now))
                    .unwrap();
                for batch in 0..engine.ground_vehicles.as_ref().unwrap().batch_count() {
                    engine.current_ground_batch(batch, 2, now as u32).unwrap();
                }
            }
        }
    }
}

/// Some of its doors are over the edge then. A bot gets out all the same. Of a
/// whole crew some may find no room left within reach of the doors, and come
/// back with the wave as beside a wall; nobody stands outside the world.
#[test]
fn bots_get_out_of_a_vehicle_at_the_edge_of_the_world() {
    let crews = [
        (Escort, &[WHEEL][..]),
        (Escort, &[WHEEL, GUN][..]),
        (Apc, &[WHEEL][..]),
        (Apc, &[WHEEL, GUN, 2, 3][..]),
    ];
    for (kind, seats) in crews {
        for edge in [0.1_f32, 2047.9] {
            for degrees in [0., 90., 180., 270.] {
                let (mut engine, vehicle, bot) = fixture(kind);
                let crew = fill(&mut engine, bot, vehicle, seats);
                engine.collision_world = Some(ground_at(engine.map_name(), edge.into()));
                let turn = turned([0., 1., 0.], degrees);
                put_vehicle(&mut engine, vehicle, [edge, 3., 100.], turn);
                engine.carry_occupants(vehicle, at(1000)).unwrap();
                let mut out: Vec<CharacterPosition> = Vec::new();
                for &bot in &crew {
                    let left = engine.bot_leaves_vehicle(bot, "test", at(1100), 1);
                    let feet = feet(&engine, bot);
                    feet.validate().unwrap();
                    if left.unwrap() == BotExit::OnFoot {
                        stands_beside(&engine, feet, [edge, 3., 100.]);
                        assert!(!out.iter().any(|a| ground_exits::overlaps(*a, feet)));
                        out.push(feet);
                    }
                }
                assert!(!out.is_empty(), "{kind:?} {edge} {degrees}");
                no_bot_aboard(&engine, vehicle);
            }
        }
    }
}

/// [`ground`], flat, round (`x`, 2, 100).
fn ground_at(map: &str, x: f64) -> collision::CollisionWorld {
    let vertices = [-20., 20.].map(|side| [80., 120.].map(|z| [x + side, 2., z]));
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"ground","triangles":[[0,1,2],[2,1,3]],
                "vertices_xyz":vertices.concat()}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

#[test]
fn a_new_match_or_map_leaves_no_bot_in_a_vehicle() {
    type Reset = fn(&mut Engine<Vec<u8>>);
    let resets: [Reset; 2] = [
        |engine| engine.clear_bot_world(),
        |engine| engine.reset_objective_world(),
    ];
    for kind in [Escort, Apc] {
        for reset in resets {
            let (mut engine, vehicle, bot) = fixture(kind);
            let gunner = another_bot(&mut engine, bot, 1);
            seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
            seat_bot(&mut engine, gunner, vehicle, GUN, None);
            reset(&mut engine);
            assert_eq!(engine.bots_aboard(vehicle).count(), 0);
            assert_eq!(engine.ground_occupants(vehicle, Count::Everyone).count(), 0);
            assert!(engine.bot_driver(vehicle).is_none());
            assert!(engine.ground_bot_gunner(vehicle).is_none());
            let runtime = engine.ground_runtime.as_ref().unwrap();
            assert!(
                runtime
                    .vehicles()
                    .all(|v| v.turret.as_ref().is_none_or(|t| !t.has_grant()))
            );
        }
    }
}

#[test]
fn a_turret_grant_never_outlives_the_bots_seat() {
    type Change = fn(&mut bot_registry::WorldBot);
    let stale: [(&str, Change); 6] = [
        ("dead", |bot| bot.health = 0),
        ("new life", |bot| {
            bot.target.runtime.as_mut().unwrap().generation += 1
        }),
        ("on foot", |bot| bot.seat = None),
        ("another seat", |bot| {
            bot.seat = Some(BotSeat::at(SeatIdentity::Ground(in_seat(8, 2)), at(1)));
        }),
        ("another vehicle", |bot| {
            bot.seat = Some(BotSeat::at(SeatIdentity::Ground(in_seat(9, GUN)), at(1)));
        }),
        ("another side", |bot| bot.target.faction = 0),
    ];
    for (why, change) in stale {
        let (mut engine, vehicle, bot) = fixture(Apc);
        seat_bot(&mut engine, bot, vehicle, GUN, None);
        engine.revoke_stale_bot_ground_turrets();
        assert_eq!(gun_owner_now(&engine, vehicle), bot);
        change(engine.bot_registry.bots.get_mut(&bot).unwrap());
        engine.revoke_stale_bot_ground_turrets();
        assert!(!gun(&engine, vehicle).has_grant(), "{why}");
        assert_eq!(gun_owner_now(&engine, vehicle), NOBODY, "{why}");
    }
}

/// Work that kills the gunner is dropped again.
#[test]
fn a_death_that_is_rolled_back_leaves_the_bot_its_gun() {
    let (mut engine, vehicle, bot) = fixture(Escort);
    seat_bot(&mut engine, bot, vehicle, GUN, None);
    let generation = life(&engine, bot);
    let before = engine.character_effect_savepoint();
    dies(&mut engine, bot, 1100);
    assert!(!gun(&engine, vehicle).has_grant());
    engine.restore_character_effect_savepoint(before).unwrap();
    assert_eq!(bot_seat(&engine, bot), Some((GUN, GUN)));
    assert!(gun(&engine, vehicle).bot_grant(bot, generation));
    assert_eq!(gun_owner_now(&engine, vehicle), bot);
}

/// Work that kills the gunner is prepared, dropped again and only then recorded.
/// The vehicle's state it puts back was copied after the drop, with the grant.
#[test]
fn a_gunner_killed_by_a_volume_or_a_respawn_leaves_no_grant() {
    for respawn in [false, true] {
        let (mut engine, vehicle, bot) = fixture_in(two_escorts_engine(), Escort, 4);
        // Dressed so that it can be hurt.
        engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
        let known = engine.bot_registry.bots.get_mut(&bot).unwrap();
        known.target.loadout.inventories[0].slots[12] = Some(3);
        seat_bot(&mut engine, bot, vehicle, GUN, None);
        let place = feet(&engine, bot);
        let mut native = engine.owned_acquisition_characters();
        if respawn {
            // A world with nothing in it that could stop a body.
            let empty = json!({
                "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
                "metadata":{"map_name":engine.map_name(),"build":"synthetic",
                    "coverage":"complete","provenance":["synthetic"],"unknowns":[]},
                "instances":[]
            });
            let empty = empty.to_string();
            engine.collision_world = Some(
                collision::CollisionWorld::from_bytes(empty.as_bytes(), Default::default())
                    .unwrap(),
            );
            let runtime = engine.ground_runtime.as_ref().unwrap();
            let spare = runtime.get(5).unwrap();
            let request = acquisition_spawn_effects::RespawnRequest {
                source: spare.key,
                point: acquisition_ground_runtime::QualifiedRespawn {
                    spawn_point_index: 17,
                    spawn_point_token: 1017,
                    active: true,
                    pose: Pose {
                        position: place,
                        ..spare.pose
                    },
                },
                initial: false,
                physics: Default::default(),
                filter_rows: [u32::MAX; 32],
                now: at(1100),
            };
            let prepared = engine
                .prepare_existing_acquisition_respawn(request, &native)
                .unwrap();
            assert!(gun(&engine, vehicle).has_grant());
            engine
                .record_existing_acquisition_respawn(prepared, &mut native, 1)
                .unwrap();
        } else {
            let request = acquisition_volume_effects::VolumeRequest {
                query: dynamic_collision::QueryBox {
                    pose: dynamic_collision::Pose::at(
                        [place.x, place.y + 0.9, place.z].map(f64::from),
                    ),
                    half_extents: [0.2; 3],
                    radius: 0.05,
                },
                arguments: acquisition_volume_damage::Arguments {
                    player_damage: -1.,
                    ground_vehicle_damage: 0.,
                    mine_damage: 0.,
                    apply_to_team: -1,
                },
                row6: u32::MAX,
                limits: Default::default(),
                now: at(1100),
            };
            let prepared = engine.prepare_acquisition_volume(request, &native).unwrap();
            assert!(gun(&engine, vehicle).has_grant());
            engine
                .record_acquisition_volume(prepared, &mut native, 1)
                .unwrap();
        }
        assert_eq!(engine.bot_registry.bots[&bot].health, 0, "{respawn}");
        assert_eq!(bot_seat(&engine, bot), None);
        assert!(!gun(&engine, vehicle).has_grant(), "{respawn}");
        assert_eq!(gun_owner_now(&engine, vehicle), NOBODY);
    }
}

/// The grant would have to be refused: the bot must not give way for nothing.
#[test]
fn a_bot_keeps_the_gun_while_another_players_queue_has_no_room_for_the_grant() {
    for room in [2, 3] {
        let (mut engine, vehicle, bot) = fixture(Escort);
        let own = player(&engine);
        ready_on_foot(&mut engine, 9, 11);
        focus(&mut engine, own);
        let mut seen = Clients::default();
        seat_bot(&mut engine, bot, vehicle, GUN, None);
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        seen.catch_up(&mut engine);
        // Its client reads nothing now.
        let other = engine.peers.values_mut().next().unwrap();
        to_deploy_screen(other);
        while other.ordinary_shared_len() + room < other.shared_queue_limit {
            other.queue_shared(vec![0]);
        }
        let refused = ask(&mut engine, &mut seen, vehicle, GUN, 1600);
        let moved = room == 3;
        assert_eq!(refused.is_none(), moved, "{refused:?}");
        assert_eq!(own_seat(&engine) == Some(GUN), moved);
        assert_eq!(bot_seat(&engine, bot) == Some((GUN, GUN)), !moved);
        assert_eq!(
            records(&engine, "bot_seat_refused").len(),
            usize::from(!moved)
        );
    }
}

/// A vehicle nobody can drive has the same exits as any other.
#[test]
fn a_vehicle_without_a_wheel_lets_nobody_out_into_a_wall_or_another() {
    let boxes = places().pop().unwrap().3;
    for walled in [false, true] {
        let (mut engine, vehicle, bot) = fixture(Apc);
        engine
            .ground_vehicles
            .as_mut()
            .unwrap()
            .remove_driver_seats();
        let around = if walled { &boxes[..] } else { &[] };
        engine.collision_world = Some(ground(engine.map_name(), 0., around));
        put_vehicle(
            &mut engine,
            vehicle,
            [100., 3., 100.],
            turned([0., 1., 0.], 90.),
        );
        let creation = engine.current_ground_vehicle(vehicle).unwrap();
        let exit = |engine: &Engine<Vec<u8>>, given: &[CharacterPosition]| {
            let catalog = engine.spawn_catalog.as_ref().unwrap();
            engine
                .current_ground_exit_with_reserved(&creation, 0, catalog, 1, given)
                .unwrap()
                .exit
                .position
        };
        // Without bots in vehicles, the authored one.
        let authored = creation.exit_policy().unwrap().exit(u32::MAX).unwrap();
        assert_eq!(exit(&engine, &[]), authored.position);
        seat_bot(&mut engine, bot, vehicle, 2, None);
        let first = exit(&engine, &[]);
        stands_beside(&engine, first, [100., 3., 100.]);
        let second = exit(&engine, &[first]);
        assert!(!ground_exits::overlaps(first, second));
        stands_beside(&engine, second, [100., 3., 100.]);
        // Nobody is kept in where the map's geometry is not known.
        engine.collision_world = None;
        assert_eq!(exit(&engine, &[]), authored.position);
    }
}

/// Both exit points are blocked, and others get out at the same moment.
#[test]
fn the_search_for_an_exit_avoids_the_places_just_given_to_others() {
    let mut searched = 0;
    for (name, rotation, slope, boxes) in places() {
        let (mut engine, vehicle, bot) = fixture(Escort);
        engine.collision_world = Some(ground(engine.map_name(), slope, &boxes));
        put_vehicle(&mut engine, vehicle, [100., 3., 100.], rotation);
        seat_bot(&mut engine, bot, vehicle, 2, None);
        let creation = engine.current_ground_vehicle(vehicle).unwrap();
        let catalog = engine.spawn_catalog.as_ref().unwrap();
        let mut given = Vec::new();
        for _ in 0..4 {
            let found = engine
                .current_ground_exit_with_reserved(&creation, bot, catalog, 1, &given)
                .unwrap();
            let place = found.exit.position;
            let taken = given
                .iter()
                .any(|other| ground_exits::overlaps(*other, place));
            assert!(!taken, "{name}: {place:?} beside {given:?}");
            searched += usize::from(found.fallback == Some("nearby_search"));
            given.push(place);
        }
    }
    assert!(searched > 4, "{searched}");
}

#[test]
fn a_failed_record_changes_nothing() {
    for case in [
        "board",
        "change",
        "leave",
        "remove",
        "player asks",
        "player asks, full",
    ] {
        let (mut engine, vehicle, bot) = fixture(Escort);
        if case != "board" {
            seat_bot(&mut engine, bot, vehicle, GUN, None);
        }
        if case == "player asks, full" {
            let mate = another_bot(&mut engine, bot, 1);
            seat_bot(&mut engine, mate, vehicle, WHEEL, None);
        }
        if case == "remove" {
            no_room(&mut engine);
        }
        walk_to(&mut engine, [104., FLOOR, 96.], 1500);
        let before = look(&engine, vehicle);
        engine.max_log = 0;
        let failed = match case {
            "board" => {
                engine.seat_bot_in_vehicle(bot, in_seat(vehicle, GUN), None, "test", at(1600), 1)
            }
            "change" => engine.seat_bot_in_vehicle(
                bot,
                in_seat(vehicle, WHEEL),
                Some(3),
                "test",
                at(1600),
                1,
            ),
            "leave" | "remove" => engine
                .bot_leaves_vehicle(bot, "test", at(1600), 1)
                .map(|_| ()),
            _ => {
                let mut wire = 0x0216u16.to_be_bytes().to_vec();
                for word in [0x0100_0000 | u32::from(vehicle), 1, 0x0380_0003] {
                    wire.extend(word.to_be_bytes());
                }
                dispatch(&mut engine, &wire, 1600).map(|_| ())
            }
        };
        assert_eq!(failed, Err("log_limit_reached"), "{case}");
        assert_eq!(look(&engine, vehicle), before, "{case}");
    }
}

#[test]
fn a_vehicle_with_bots_is_boarded_from_as_far_as_an_empty_one() {
    let mut reach = Vec::new();
    for driven in [false, true] {
        let from_there = |away: f32| {
            let (mut engine, vehicle, bot) = fixture(Escort);
            if driven {
                seat_bot(&mut engine, bot, vehicle, WHEEL, None);
            }
            walk_to(&mut engine, [100. + away, FLOOR, 100.], 1500);
            let mut seen = Clients::default();
            let refused = ask(&mut engine, &mut seen, vehicle, WHEEL, 1600).is_some();
            // Nobody gives a seat up for someone who can't reach it.
            assert_eq!(engine.bot_driver(vehicle).is_some(), driven && refused);
            refused
        };
        reach.push([3., 4., 5., 6., 8., 12., 20.].map(from_there));
    }
    assert_eq!(reach[0], reach[1]);
    assert!(!reach[0][0] && reach[0][6], "{reach:?}");
}

#[test]
fn a_gunport_request_reaches_past_the_bots() {
    // A 2.12 APC: passengers in 5 to 15, and gunports 2 to 4 nobody serves.
    let (mut engine, vehicle, bot) = fixture(Apc);
    engine
        .ground_vehicles
        .as_mut()
        .unwrap()
        .use_v212_apc_seats();
    let who = player(&engine);
    let mut seen = Clients::default();
    seat_bot(&mut engine, bot, vehicle, WHEEL, Some(5));
    walk_to(&mut engine, [104., FLOOR, 96.], 1500);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 1600), None);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 3, 1700), None);
    seen.catch_up(&mut engine);
    // The lowest free passenger seat: not the one the driver is shown in.
    assert_eq!(own_seat(&engine), Some(6));
    assert_eq!(
        (seen[who].seat(who), seen[who].seat(bot)),
        (Some(6), Some(5))
    );
}

#[test]
fn a_bot_of_no_owning_squad_makes_room_when_the_rest_is_held() {
    // The 2.12 APC of squad 1 has eleven places, eight held for that squad.
    let (mut engine, vehicle, bot) = squad_owned();
    engine
        .ground_vehicles
        .as_mut()
        .unwrap()
        .use_v212_apc_seats();
    let mut seen = Clients::default();
    seat_bot(&mut engine, bot, vehicle, WHEEL, None);
    let guests: Vec<_> = [5, 6, 7]
        .map(|seat| {
            let guest = another_bot(&mut engine, bot, 2);
            seat_bot(&mut engine, guest, vehicle, seat, None);
            guest
        })
        .into();
    walk_to(&mut engine, [104., FLOOR, 96.], 1500);
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 9, 1600), None);
    assert_eq!(own_seat(&engine), Some(9));
    assert_eq!(bot_seat(&engine, bot), Some((WHEEL, WHEEL)));
    let still: Vec<_> = guests.iter().map(|bot| bot_seat(&engine, *bot)).collect();
    assert_eq!(still, [Some((5, 5)), Some((6, 6)), None]);
}

#[test]
fn may_have_ground_seat_ignores_bots_distance_and_history_only() {
    let (mut engine, vehicle, bot) = fixture(Escort);
    seat_bot(&mut engine, bot, vehicle, WHEEL, Some(3));
    walk_to(&mut engine, [118., FLOOR, 118.], 1500);
    let may = |engine: &Engine<Vec<u8>>, seat| {
        engine.may_have_ground_seat(engine.active.as_ref().unwrap(), vehicle, seat, at(60_000))
    };
    assert!([WHEEL, GUN, 2, 3].iter().all(|seat| may(&engine, *seat)));
    assert!(!may(&engine, 9));
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .faction = 0;
    assert!(!may(&engine, WHEEL));
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .faction = 1;
    ready_on_foot(&mut engine, 7, 100);
    engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, WHEEL));
    focus(&mut engine, 3);
    assert!(!may(&engine, WHEEL) && may(&engine, GUN));
}

/// Every refusal of a ground seat, in the order the checks are made: each step
/// puts right only what the answer before it named.
#[test]
fn without_bots_aboard_every_ground_seat_answer_is_as_before() {
    let (mut engine, vehicle, _) = fixture(Escort);
    let mut seen = Clients::default();
    let mut now = 9000;
    let mut answer = |engine: &mut Engine<Vec<u8>>, seat| {
        now += 10;
        ask(engine, &mut seen, vehicle, seat, now)
    };
    walk_to(&mut engine, [118., FLOOR, 118.], 8900);
    ready_on_foot(&mut engine, 7, 100);
    ready_on_foot(&mut engine, 8, 100);
    for (who, seat) in [(7, 2), (8, WHEEL)] {
        focus(&mut engine, who);
        engine.active.as_mut().unwrap().ground_seat = Some(in_seat(vehicle, seat));
    }
    focus(&mut engine, 3);
    let runtime = engine.ground_runtime.clone();
    let destroyed = engine.ground_runtime.as_mut().unwrap();
    let key = destroyed.get(vehicle).unwrap().key;
    destroyed.apply_lethal(key, u32::MAX, true).unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.ready_for_updates = false;
    actor.ground_seat = Some(in_seat(vehicle, 3));
    actor.ground_vehicle_batch = 0;
    actor.reservation.character.faction = 0;
    let said = |code: &str| Some(code.to_owned());
    assert_eq!(answer(&mut engine, 9), said("invalid_ground_mount_target"));
    assert_eq!(
        answer(&mut engine, 3),
        said("ground_vehicle_not_operational")
    );
    engine.ground_runtime = runtime;
    assert_eq!(
        answer(&mut engine, 3),
        said("ground_mount_requires_living_actor")
    );
    from_deploy_screen(engine.active.as_mut().unwrap());
    assert_eq!(answer(&mut engine, 3), said("must_exit_current_seat"));
    engine.active.as_mut().unwrap().ground_seat = None;
    assert_eq!(
        answer(&mut engine, 3),
        said("ground_vehicle_creation_required")
    );
    engine.active.as_mut().unwrap().ground_vehicle_batch = 1;
    assert_eq!(
        answer(&mut engine, 2),
        said("passenger_vehicle_side_mismatch")
    );
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .faction = 1;
    assert_eq!(
        answer(&mut engine, 2),
        said("ground_passenger_seat_occupied")
    );
    assert_eq!(answer(&mut engine, 3), said("ground_passenger_seats_full"));
    let id = "synthetic-reservation-0008";
    engine.peers.get_mut(id).unwrap().ground_seat = None;
    assert_eq!(answer(&mut engine, 3), said("ground_mount_out_of_range"));
    walk_to(&mut engine, [104., FLOOR, 96.], 9095);
    assert_eq!(answer(&mut engine, 3), None);
    assert!(records(&engine, "bot_seat").is_empty());
    assert!(records(&engine, "bot_seat_refused").is_empty());
}

/// A bot of the vehicle's side that every player has met, put straight into a
/// seat of `vehicle` in another fixture's world.
pub(crate) fn board(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u16,
    seat: u8,
    shown: Option<u8>,
    now: u64,
) -> u16 {
    let bot = match engine.bot_registry.bots.keys().next_back().copied() {
        Some(first) => another_bot(engine, first, 1),
        None => {
            let bot = add_bot(engine, 1, 1);
            let known = engine.bot_registry.bots.get_mut(&bot).unwrap();
            known.target.object_index = bot;
            meet(engine, bot);
            bot
        }
    };
    adopt_population(engine, 8);
    let place = engine.current_ground_vehicle(vehicle).unwrap().position;
    stand(engine, bot, [place.x, place.y - 1., place.z + 5.]);
    engine
        .seat_bot_in_vehicle(bot, in_seat(vehicle, seat), shown, "test", at(now), 1)
        .unwrap();
    bot
}

/// What every player's client believes from all that waits for it, in order.
pub(crate) struct Sight(Clients);

impl Sight {
    pub(crate) fn of(engine: &Engine<Vec<u8>>) -> Self {
        let mut seen = Clients::default();
        for actor in engine.active.iter().chain(engine.peers.values()) {
            let client = seen.0.entry(actor.reservation.player).or_default();
            for wire in &actor.pending_shared {
                client.read(wire, engine.wire_profile);
            }
            client.settled();
        }
        Self(seen)
    }

    pub(crate) fn seat(&self, player: u16, character: u16) -> Option<u8> {
        self.0[player].seat(character)
    }

    pub(crate) fn place(&self, player: u16, character: u16) -> CharacterPosition {
        self.0[player].places[&character]
    }

    pub(crate) fn wheel_and_gun(&self, player: u16, vehicle: u16) -> (Option<u16>, Option<u16>) {
        let client = &self.0[player];
        (
            client.wheels.get(&vehicle).copied(),
            client.guns.get(&vehicle).copied(),
        )
    }
}

#[test]
fn bots_leave_gunports_to_players_and_still_give_up_the_roof() {
    let (mut engine, vehicle, bot) = fixture(Apc);
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    catalog.use_v212_apc_seats();
    catalog.set_turret_policies(crate::ground_turrets::tests::port_policies(vehicle));
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .configure_turrets(catalog);
    engine.active.as_mut().unwrap().ground_vehicle_batch = catalog.batch_count();
    for port in 2..=4 {
        assert_eq!(
            engine
                .seat_bot_in_vehicle(bot, in_seat(vehicle, port), None, "test", at(900), 1)
                .err(),
            Some("bot_seat_invalid")
        );
    }
    seat_bot(&mut engine, bot, vehicle, GUN, None);
    walk_to(&mut engine, [104., FLOOR, 96.], 1500);
    let mut seen = Clients::default();
    assert_eq!(ask(&mut engine, &mut seen, vehicle, 2, 1600), None);
    assert_eq!(own_seat(&engine), Some(2));
    assert_eq!(bot_seat(&engine, bot), Some((GUN, GUN)));
    assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, 1700), None);
    assert_eq!(own_seat(&engine), Some(GUN));
    assert!(bot_seat(&engine, bot).is_none_or(|(seat, _)| !(1..=4).contains(&seat)));
}
