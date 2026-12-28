//! SYNTHETIC: a player aboard asks for the wheel of a vehicle a bot drives, and
//! gets it a moment after its client was last told where the vehicle is
//! (`bot_vehicles_wheel_pause.rs`). Every map, vehicle and number here is
//! invented.
use super::*;
use crate::protocol_v212::hold::{Hold, Holds};

/// Another player, on foot far away. Its client has the vehicle too.
const BYSTANDER: u16 = 7;

/// A frame that left for a player's client, and when.
struct Sent {
    at: u64,
    to: u16,
    wire: Vec<u8>,
}

struct Lab {
    engine: Engine<Vec<u8>>,
    vehicle: u16,
    bot: u16,
    who: u16,
    now: u64,
    sent: Vec<Sent>,
}

impl Lab {
    /// The player sits at the gun and a bot has the wheel; the trip begins at
    /// [`T0`].
    fn aboard(pause: &str) -> Self {
        let (mut engine, vehicle, bot) = world();
        let who = player(&engine);
        set_pause(&mut engine, pause);
        ready_on_foot(&mut engine, BYSTANDER, 100);
        walk_to(&mut engine, AWAY, T0 - 1400);
        focus(&mut engine, who);
        walk_to(&mut engine, [START + 2., FLOOR, LINE_Z + 4.], T0 - 1100);
        let mut seen = Clients::default();
        assert_eq!(ask(&mut engine, &mut seen, vehicle, GUN, T0 - 1000), None);
        set_off(&mut engine, bot, vehicle, &[]);
        Self {
            engine,
            vehicle,
            bot,
            who,
            now: T0,
            sent: Vec::new(),
        }
    }

    fn at_full_speed(pause: &str) -> Self {
        let mut lab = Self::aboard(pause);
        lab.until(9.);
        lab.sent.clear();
        lab
    }

    /// Tick until it does about `mps`.
    fn until(&mut self, mps: f64) {
        while speed(&self.engine, self.vehicle) < mps - 0.1 {
            self.tick(50);
            assert!(self.now < T0 + 6000, "it stays slow");
        }
    }

    /// The next world tick, `ms` after the last one.
    fn tick(&mut self, ms: u64) {
        self.now += ms;
        self.tick_at(self.now);
    }

    fn tick_at(&mut self, now: u64) {
        let messages = self.engine.tick_wheel_pauses(at(now), 1).unwrap();
        self.engine.tick_bot_vehicles(at(now), 1).unwrap();
        self.send(messages, now);
    }

    fn ticks(&mut self, count: usize) {
        (0..count).for_each(|_| self.tick(50));
    }

    fn send(&mut self, messages: Vec<OutboundMessage>, now: u64) {
        let frames = self.engine.drain_shared(messages, 1).unwrap();
        self.sent.extend(frames.into_iter().map(|frame| Sent {
            at: now,
            to: frame.player_id,
            wire: protocol::decode_hex(&frame.payload_hex),
        }));
    }

    /// `player` presses a key; the record of its request.
    fn asks(&mut self, player: u16, mount: bool, seat: u8, now: u64) -> Value {
        focus(&mut self.engine, player);
        let mut wire = if mount { 0x0216u16 } else { 0x0217 }
            .to_be_bytes()
            .to_vec();
        for word in [
            0x0100_0000 | u32::from(self.vehicle),
            seat.into(),
            0x0380_0000 | u32::from(player),
        ] {
            wire.extend(word.to_be_bytes());
        }
        if !mount {
            wire.extend(90u32.to_be_bytes());
        }
        let before = self.engine.active.as_ref().unwrap().outbound_sequence;
        let messages = dispatch(&mut self.engine, &wire, now).unwrap();
        // As `apply_shared` does.
        let actor = self.engine.active.as_ref().unwrap();
        if actor.outbound_sequence > before {
            let packet = actor.replication_history.last().unwrap();
            for peer in self.engine.peers.values_mut() {
                peer.queue_shared(packet.clone());
            }
        }
        self.send(messages, now);
        records(&self.engine, "event").pop().unwrap()
    }

    /// The player asks for the wheel `ms` after the last tick.
    fn asks_for_wheel(&mut self, ms: u64) -> Value {
        self.asks(self.who, true, WHEEL, self.now + ms)
    }

    fn actor(&mut self, player: u16) -> &mut Active {
        let actors = self.engine.active.iter_mut();
        let mut actors = actors.chain(self.engine.peers.values_mut());
        actors.find(|a| a.reservation.player == player).unwrap()
    }

    fn seat(&mut self, player: u16) -> Option<u8> {
        self.actor(player).ground_seat.map(|seat| seat.seat)
    }

    /// When the client of `player` was told where the vehicle is, and where.
    fn poses(&self, player: u16) -> Vec<(u64, f32)> {
        let of = |sent: &Sent| {
            let client = read(&self.engine, &sent.wire);
            let place = client.vehicles.get(&self.vehicle)?;
            Some((sent.at, place.x))
        };
        let sent = self.sent.iter().filter(|sent| sent.to == player);
        sent.filter_map(of).collect()
    }

    /// When the client of `player` was told that `player` is in the seat at the
    /// wheel.
    fn granted(&self, player: u16) -> Option<u64> {
        let mut sent = self.sent.iter().filter(|sent| sent.to == player);
        sent.find(|sent| read(&self.engine, &sent.wire).seat(player) == Some(WHEEL))
            .map(|sent| sent.at)
    }

    fn pauses(&self) -> Vec<Value> {
        records(&self.engine, "wheel_pause")
    }

    /// The one pause there was: given or not, and why it was over.
    fn ended(&self) -> (bool, String) {
        let rows = self.pauses();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(self.engine.bot_vehicles.pauses.is_empty());
        let ended = rows[0]["ended"].as_str().unwrap().to_owned();
        (rows[0]["given"].as_bool().unwrap(), ended)
    }
}

fn read(engine: &Engine<Vec<u8>>, wire: &[u8]) -> Client {
    let mut client = Client::default();
    client.read(wire, engine.wire_profile);
    client
}

fn set_pause(engine: &mut Engine<Vec<u8>>, ms: &str) {
    let config = engine.v212.unwrap().config();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config.with_wheel_pause(Some(ms)).unwrap(),
    ));
}

#[test]
fn whoever_asks_for_the_wheel_is_told_no_place_until_it_is_theirs() {
    let mut lab = Lab::at_full_speed("100");
    let from = x(&lab.engine, lab.vehicle);
    let row = lab.asks_for_wheel(10);
    // Taken up, and not carried out yet.
    assert_eq!(row["gameplay_denial"], Value::Null);
    assert_eq!(row["messages"], json!([]));
    assert_eq!(row["decoded"]["wheel_pause_ms"], 100);
    assert_eq!(row["decoded"]["transition_sent"], false);
    assert_eq!(lab.seat(lab.who), Some(GUN));
    assert!(lab.engine.bot_vehicles.drives(lab.vehicle));

    lab.ticks(2);
    assert_eq!(lab.seat(lab.who), Some(GUN));
    assert_eq!(bot_seat(&lab.engine, lab.bot), Some((WHEEL, 2)));
    let there = x(&lab.engine, lab.vehicle);
    assert!((0.8..1.).contains(&(there - from)), "{from} {there}");
    lab.tick(50);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    assert_eq!(lab.engine.ground_driver_owner(lab.vehicle), Some(lab.who));
    // As ever: the trip is over and the bot sits where it was shown.
    assert_eq!(
        states(&lab.engine).last().unwrap(),
        "ended player_took_wheel"
    );
    assert_eq!(bot_seat(&lab.engine, lab.bot), Some((2, 2)));
    assert_eq!(x(&lab.engine, lab.vehicle), there);

    let begun = lab.now - 150;
    assert_eq!(lab.poses(lab.who), []);
    assert_eq!(lab.granted(lab.who), Some(begun + 150));
    let told: Vec<_> = lab.poses(BYSTANDER);
    let times: Vec<_> = told.iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [begun + 50, begun + 100]);
    assert!(told[0].1 > from && told[1].1 > told[0].1, "{told:?}");
    assert_eq!(lab.ended(), (true, "time".into()));
    let row = lab.pauses().pop().unwrap();
    assert_eq!(row["vehicle_index"], lab.vehicle);
    assert_eq!(row["player"], lab.who);
    assert_eq!(row["lasted_ms"], 140);
    assert_eq!(row["timestamp_ms"], begun + 150);
    assert!((8.8..=9.).contains(&row["speed_mps"].as_f64().unwrap()));
    lab.ticks(10);
    assert_eq!(lab.poses(lab.who), [], "its own client drives now");
}

/// The world tick itself gives it, and before the vehicles move.
#[test]
fn the_world_tick_gives_the_wheel() {
    let mut lab = Lab::at_full_speed("100");
    lab.engine.enable_world_ticks();
    // The bots there are stay, and none are added.
    lab.engine.bot_registry.config = None;
    lab.asks_for_wheel(10);
    let mut there = 0.;
    for step in 1..=3 {
        assert_eq!(lab.seat(lab.who), Some(GUN));
        there = x(&lab.engine, lab.vehicle);
        let now = at(lab.now + 50 * step);
        let response = lab.engine.tick_world(now, 1, format!("tick-{step}"));
        assert!(response.ok, "{:?}", response.error);
        let told = response.messages.iter().any(|m| m.player_id == lab.who);
        assert_eq!(told, step == 3, "{step}");
    }
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    assert_eq!(x(&lab.engine, lab.vehicle), there);
    assert_eq!(lab.ended(), (true, "time".into()));
}

/// The same messages in the same order as without a pause, only later.
#[test]
fn the_change_itself_is_what_it_was() {
    let change = |pause: &str| {
        let mut lab = Lab::at_full_speed(pause);
        lab.asks_for_wheel(10);
        lab.ticks(3);
        let engine = &lab.engine;
        let profile = engine.wire_profile;
        let told = [lab.who, BYSTANDER].map(|player| -> Vec<_> {
            let mine = lab.sent.iter().filter(|sent| sent.to == player);
            let wires = mine.map(|sent| (&sent.wire, read(engine, &sent.wire)));
            // Without number and time, and without the places.
            wires
                .filter(|(_, client)| client.vehicles.is_empty())
                .map(|(wire, _)| {
                    let bits = profile.header_bits();
                    let mut rest = wire[bits / 8..].to_vec();
                    rest[0] &= 0xff >> (bits % 8);
                    rest
                })
                .collect()
        });
        let moves: Vec<_> = records(engine, "bot_seat")
            .into_iter()
            .filter(|row| row["reason"] == "player_took_seat")
            .map(|row| (row["from_seat"].clone(), row["to_seat"].clone()))
            .collect();
        (told, moves, states(engine))
    };
    assert_eq!(change("100"), change("0"));
}

#[test]
fn other_vehicles_go_on_for_whoever_waits() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    let other = lab.vehicle + 1;
    for index in [other, lab.vehicle] {
        let update = OwnerDynamics {
            index,
            position: Some(position([120., 3., 100.])),
            ..Default::default()
        };
        lab.engine
            .show_vehicle(update, None, at(lab.now + 20))
            .unwrap();
    }
    lab.send(Vec::new(), lab.now + 20);
    let told = |player| -> Vec<u16> {
        let sent = lab.sent.iter().filter(|sent| sent.to == player);
        sent.flat_map(|sent| read(&lab.engine, &sent.wire).vehicles.into_keys())
            .collect()
    };
    assert_eq!(told(lab.who), [other]);
    assert_eq!(told(BYSTANDER), [other, lab.vehicle]);
}

/// Whenever it is asked for, and however late the ticks come.
#[test]
fn the_last_place_is_at_least_100_ms_before_the_wheel() {
    for (asked, ticks) in [
        (0, vec![50; 2]),
        (1, vec![50; 3]),
        (49, vec![50; 3]),
        (50, vec![50; 3]),
        (10, vec![45; 3]),
        (10, vec![109, 1]),
        (10, vec![900]),
    ] {
        let mut lab = Lab::aboard("100");
        lab.until(9.);
        let last = lab.poses(lab.who).pop().unwrap().0;
        assert_eq!(last, lab.now, "it is told each tick");
        let asked = lab.now + asked;
        lab.asks(lab.who, true, WHEEL, asked);
        for ms in ticks {
            assert_eq!(lab.granted(lab.who), None);
            lab.tick(ms);
        }
        let granted = lab.granted(lab.who).unwrap();
        assert!(granted >= asked + 100, "{asked} {granted}");
        assert_eq!(lab.poses(lab.who).pop().unwrap().0, last);
    }
}

/// A place that still waits in the player's queue doesn't go out any more, nor
/// does one its client asks for again. Each update keeps its number.
#[test]
fn a_place_that_waits_or_is_asked_for_again_leaves_without_it() {
    let mut lab = Lab::at_full_speed("100");
    // The tick's updates wait, as when the replies are full.
    lab.now += 50;
    let now = lab.now;
    lab.engine.tick_bot_vehicles(at(now), 1).unwrap();
    let waiting = lab.actor(lab.who).pending_shared.len();
    assert!(waiting > 0);
    let number = lab.actor(lab.who).outbound_sequence;
    lab.asks_for_wheel(10);
    assert_eq!(
        lab.actor(lab.who).outbound_sequence,
        number + waiting as u32
    );
    assert_eq!(lab.poses(lab.who), []);
    assert_eq!(lab.poses(BYSTANDER).len(), 1);
    // What the earlier ones said of the pedals still arrives.
    let profile = lab.engine.wire_profile;
    let who = lab.who;
    let last = lab.sent.iter().rfind(|sent| sent.to == who).unwrap();
    let update = replication::ObjectUpdate::decode_with_profile(&last.wire, profile).unwrap();
    let [row] = OwnerDynamics::decode(&update, profile).unwrap()[..] else {
        panic!("one vehicle");
    };
    assert_eq!((row.index, row.position), (lab.vehicle, None));
    assert_eq!(row.rotation_xyzw, None);
    assert!(row.throttle.is_some() && row.brake.is_some());

    // All of the last second's updates, once more.
    lab.sent.clear();
    for nak in number - 10..=number + 1 {
        let header = replication::UpdateHeader {
            sequence: lab.actor(who).latest_owner_sequence + 1,
            nak_sequence: nak,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: now as u32,
        };
        let wire = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(profile)
            .unwrap();
        focus(&mut lab.engine, who);
        let messages = dispatch(&mut lab.engine, &wire, now + 20).unwrap();
        lab.send(messages, now + 20);
        let last = lab.sent.last().unwrap();
        let again = replication::ObjectUpdate::decode_with_profile(&last.wire, profile).unwrap();
        assert_eq!(again.header.sequence, nak);
    }
    assert_eq!(lab.poses(who), []);
    lab.ticks(3);
    assert_eq!(lab.granted(who), Some(lab.now));
    assert_eq!(lab.poses(who), []);
}

/// What the 2.12 layer still holds for the client may name a place: the wait
/// begins when the last of it has gone out.
#[test]
fn updates_held_for_the_client_go_out_100_ms_before_the_wheel() {
    let mut lab = Lab::at_full_speed("100");
    let dialect = lab.engine.v212.unwrap();
    let id = lab.actor(lab.who).reservation.id.clone();
    let mut holds = Holds::new(Hold::GameStateThenEnter(at(0)));
    for _ in 0..400 {
        let held = OutboundMessage {
            reservation_id: id.clone(),
            world_id: 1,
            player_id: lab.who,
            plugin_id: 1,
            payload_hex: "0008".into(),
        };
        assert!(holds.offer(&id, (held, 2), true, None, at(1)).is_none());
    }
    holds.entered(&id);
    lab.engine.v212_holds = Some(holds);
    lab.asks_for_wheel(10);
    let mut emptied = None;
    for _ in 0..8 {
        lab.now += 50;
        let now = lab.now;
        let messages = lab.engine.tick_wheel_pauses(at(now), 1).unwrap();
        lab.engine.tick_bot_vehicles(at(now), 1).unwrap();
        let mut response = Response::success("synthetic".into());
        response.messages = lab.engine.drain_shared(messages, 1).unwrap();
        lab.engine.v212_outbound(dialect, &mut response, at(now), 1);
        let holds = lab.engine.v212_holds.as_ref().unwrap();
        if emptied.is_none() && !holds.waits_for(&id) {
            emptied = Some(now);
        }
        if lab.seat(lab.who) == Some(WHEEL) {
            break;
        }
    }
    let emptied = emptied.unwrap();
    let row = lab.pauses().pop().unwrap();
    assert_eq!(row["timestamp_ms"], emptied + 100);
    assert!(row["lasted_ms"].as_u64().unwrap() > 250, "{row}");
}

/// So does what found no room in a reply: its places are in 2.12 form already
/// and can't be taken out any more.
#[test]
fn updates_that_wait_for_room_go_out_100_ms_before_the_wheel() {
    for with_holds in [false, true] {
        let mut lab = Lab::at_full_speed("100");
        let dialect = lab.engine.v212.unwrap();
        lab.engine.v212_holds = with_holds.then(|| Holds::new(Hold::Off));
        let id = lab.actor(lab.who).reservation.id.clone();
        let waiting = OutboundMessage {
            reservation_id: id.clone(),
            world_id: 1,
            player_id: lab.who,
            plugin_id: 1,
            payload_hex: "0008".into(),
        };
        let budget = lab.engine.shared_reply_limits().messages;
        let mut response = Response::success("synthetic".into());
        response.messages = vec![waiting; 4 * budget];
        lab.engine.bound_v212_reply(&mut response, true, 1);
        assert_eq!(response.messages.len(), budget);
        lab.asks_for_wheel(10);
        let mut emptied = None;
        for _ in 0..10 {
            lab.now += 50;
            let now = lab.now;
            let messages = lab.engine.tick_wheel_pauses(at(now), 1).unwrap();
            lab.engine.tick_bot_vehicles(at(now), 1).unwrap();
            let mut response = Response::success("synthetic".into());
            response.messages = lab.engine.drain_world_frame(messages, 1).unwrap();
            lab.engine.v212_outbound(dialect, &mut response, at(now), 1);
            lab.engine.bound_v212_reply(&mut response, true, 1);
            if emptied.is_none() && !lab.engine.v212_surplus.waits_for(&id) {
                emptied = Some(now);
            }
            if lab.seat(lab.who) == Some(WHEEL) {
                break;
            }
        }
        let row = lab.pauses().pop().unwrap();
        assert_eq!(row["timestamp_ms"], emptied.unwrap() + 100, "{with_holds}");
        assert!(row["lasted_ms"].as_u64().unwrap() > 200, "{row}");
    }
}

/// A direct message that waits names no place of it either.
#[test]
fn a_direct_message_that_waits_loses_the_place_too() {
    let mut lab = Lab::at_full_speed("100");
    let who = lab.who;
    lab.now += 50;
    let now = lab.now;
    lab.engine.tick_bot_vehicles(at(now), 1).unwrap();
    let (vehicle, profile) = (lab.vehicle, lab.engine.wire_profile);
    let actor = lab.actor(who);
    actor.pending_direct = std::mem::take(&mut actor.pending_shared);
    let names_it = |wire: &Vec<u8>| ground_vehicles::without_pose(wire, vehicle, profile).is_some();
    assert!(actor.pending_direct.iter().any(names_it));
    lab.asks_for_wheel(10);
    assert!(lab.actor(who).pending_direct.is_empty());
    assert_eq!(lab.poses(who), []);
}

#[test]
fn a_wait_that_ends_without_the_wheel_shows_the_vehicle_again_at_once() {
    type Leaves = fn(&mut Lab);
    let ways: [(&str, Leaves); 7] = [
        ("left_vehicle", |lab| {
            let row = lab.asks(lab.who, false, GUN, lab.now + 20);
            assert_eq!(row["gameplay_denial"], Value::Null);
        }),
        ("other_seat", |lab| {
            let row = lab.asks(lab.who, true, 3, lab.now + 20);
            assert_eq!(row["gameplay_denial"], Value::Null);
        }),
        ("died", |lab| {
            let actor = lab.actor(lab.who);
            let (generation, _) = actor.life.damage_health().unwrap();
            actor.life = CharacterLife::AwaitingRespawn { generation };
            actor.release_seat_on_death();
        }),
        ("died", |lab| {
            // Alive again before anybody looked.
            let actor = lab.actor(lab.who);
            let (generation, health_quarter_points) = actor.life.damage_health().unwrap();
            actor.life = CharacterLife::Alive {
                generation: generation + 1,
                health_quarter_points,
            };
        }),
        ("vehicle_gone", |lab| {
            let runtime = lab.engine.ground_runtime.as_mut().unwrap();
            let key = runtime.get(lab.vehicle).unwrap().key;
            runtime.apply_lethal(key, u32::MAX, true).unwrap();
        }),
        ("disconnected", |lab| {
            focus(&mut lab.engine, BYSTANDER);
            let who = lab.actor(lab.who).reservation.id.clone();
            lab.engine.peers.remove(&who).unwrap();
        }),
        ("match_ended", |lab| {
            lab.engine.match_terminal = Some(terminal())
        }),
    ];
    for (ended, leave) in ways {
        let mut lab = Lab::at_full_speed("100");
        lab.asks_for_wheel(10);
        assert!(!lab.engine.bot_vehicles.pauses.is_empty());
        leave(&mut lab);
        let at_once = matches!(ended, "left_vehicle" | "other_seat");
        assert_eq!(lab.pauses().len(), usize::from(at_once), "{ended}");
        lab.tick(50);
        assert_eq!(lab.ended(), (false, ended.into()));
        let there = x(&lab.engine, lab.vehicle);
        let told = lab.poses(lab.who);
        if ended == "disconnected" {
            assert_eq!(told, []);
        } else {
            let (_, last) = told.last().unwrap();
            assert!((last - there).abs() < 0.05, "{ended}: {last} {there}");
        }
        if at_once {
            // In the reply to that very request.
            assert_eq!(told[0].0, lab.now - 30, "{ended}");
            assert!(lab.engine.bot_vehicles.drives(lab.vehicle));
        }
        assert!(lab.engine.bot_vehicles.missed.is_empty(), "{ended}");
        // And no wheel later.
        lab.ticks(5);
        assert_eq!(lab.granted(lab.who), None, "{ended}");
        assert_eq!(lab.pauses().len(), 1);
    }
}

#[test]
fn the_wheel_is_given_at_once_when_it_is_free_or_the_vehicle_slow() {
    type Ends = fn(&mut Lab);
    let ways: [(&str, Ends); 4] = [
        ("driver_gone", |lab| {
            let bot = lab.engine.bot_registry.bots.get_mut(&lab.bot).unwrap();
            (bot.health, bot.seat) = (0, None);
        }),
        ("driver_gone", |lab| {
            let left = lab
                .engine
                .bot_leaves_vehicle(lab.bot, "test", at(lab.now + 20), 1);
            left.unwrap();
        }),
        ("slow", |lab| {
            let now = at(lab.now + 20);
            lab.engine
                .end_trip(lab.vehicle, "synthetic", now, 1)
                .unwrap();
        }),
        ("slow", |lab| {
            // It brakes for somebody.
            let until = (lab.who, at(lab.now + 5000));
            lab.engine.bot_vehicles.boarding.insert(lab.vehicle, until);
        }),
    ];
    for (n, (ended, end)) in ways.into_iter().enumerate() {
        let mut lab = Lab::aboard("500");
        lab.until(if n == 3 { 1.3 } else { 9. });
        lab.sent.clear();
        lab.asks_for_wheel(10);
        end(&mut lab);
        if n == 3 {
            while speed(&lab.engine, lab.vehicle) >= 1. {
                lab.tick(50);
                assert_eq!(lab.seat(lab.who), Some(GUN));
            }
        }
        lab.tick(50);
        assert_eq!(lab.ended(), (true, ended.into()), "{n}");
        assert_eq!(lab.seat(lab.who), Some(WHEEL));
        assert_eq!(lab.granted(lab.who), Some(lab.now));
        assert!(lab.pauses()[0]["lasted_ms"].as_u64().unwrap() < 490);
        assert_eq!(lab.poses(lab.who), []);
    }
}

/// If it can't be given in the end, the place is shown again.
#[test]
fn a_wheel_that_is_refused_in_the_end_says_why() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    // Another player got to it, which the server itself doesn't let happen.
    let wheel = in_seat(lab.vehicle, WHEEL);
    lab.actor(BYSTANDER).ground_seat = Some(wheel);
    lab.ticks(3);
    assert_eq!(lab.ended(), (false, "time".into()));
    let row = lab.pauses().pop().unwrap();
    assert_eq!(row["code"], "ground_passenger_seat_occupied");
    assert_eq!(lab.seat(lab.who), Some(GUN));
    assert_eq!(lab.poses(lab.who).last().unwrap().0, lab.now);
}

#[test]
fn asking_again_changes_nothing() {
    let mut lab = Lab::at_full_speed("100");
    let first = lab.asks_for_wheel(10);
    lab.tick(50);
    let again = lab.asks_for_wheel(10);
    for part in ["decoded", "messages", "gameplay_denial"] {
        assert_eq!(first[part], again[part], "{part}");
    }
    lab.ticks(2);
    assert_eq!(lab.granted(lab.who), Some(lab.now));
    assert_eq!(lab.ended(), (true, "time".into()));
    assert_eq!(lab.pauses()[0]["lasted_ms"], 140);
    let moved = records(&lab.engine, "bot_seat");
    let made_room = moved.iter().filter(|m| m["reason"] == "player_took_seat");
    assert_eq!(made_room.count(), 1);
}

#[test]
fn a_second_player_is_refused_as_if_the_wheel_were_taken() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    let there = x(&lab.engine, lab.vehicle);
    focus(&mut lab.engine, BYSTANDER);
    walk_to(
        &mut lab.engine,
        [there + 1., FLOOR, LINE_Z + 4.],
        lab.now + 15,
    );
    let during = lab.asks(BYSTANDER, true, WHEEL, lab.now + 20);
    assert_eq!(during["gameplay_denial"], "ground_passenger_seat_occupied");
    assert_eq!(lab.seat(BYSTANDER), None);
    assert_eq!(bot_seat(&lab.engine, lab.bot), Some((WHEEL, 2)));
    lab.ticks(3);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    let after = lab.asks(BYSTANDER, true, WHEEL, lab.now + 10);
    for part in ["decoded", "messages", "gameplay_denial"] {
        assert_eq!(during[part], after[part], "{part}");
    }
}

/// Everything a run wrote and sent.
fn run(pause: &str, scene: fn(&mut Lab)) -> (String, Vec<(u64, u16, Vec<u8>)>) {
    let mut lab = Lab::aboard(pause);
    scene(&mut lab);
    lab.ticks(6);
    assert!(lab.pauses().is_empty());
    let sent = lab.sent.into_iter().map(|s| (s.at, s.to, s.wire));
    (
        String::from_utf8(lab.engine.writer).unwrap(),
        sent.collect(),
    )
}

#[test]
fn a_change_that_needs_no_wait_is_the_same_to_the_bit() {
    type Scene = fn(&mut Lab);
    let scenes: [(&str, Scene); 5] = [
        ("it stands", |lab| {
            let row = lab.asks_for_wheel(10);
            assert_eq!(row["decoded"]["transition_sent"], true);
        }),
        ("it is slow", |lab| {
            lab.until(0.6);
            assert!((0.1..1.).contains(&speed(&lab.engine, lab.vehicle)));
            let row = lab.asks_for_wheel(10);
            assert_eq!(row["decoded"]["transition_sent"], true);
        }),
        ("a player drives", |lab| {
            let row = lab.asks_for_wheel(10);
            assert_eq!(row["decoded"]["transition_sent"], true);
            let row = lab.asks(BYSTANDER, true, WHEEL, lab.now + 20);
            assert_eq!(row["gameplay_denial"], "ground_passenger_seat_occupied");
        }),
        ("nobody drives", |lab| {
            lab.until(9.);
            let bot = lab.engine.bot_registry.bots.get_mut(&lab.bot).unwrap();
            (bot.health, bot.seat) = (0, None);
            lab.tick(50);
            let row = lab.asks_for_wheel(10);
            assert_eq!(row["decoded"]["transition_sent"], true);
        }),
        ("another seat", |lab| {
            lab.until(9.);
            let row = lab.asks(lab.who, true, 3, lab.now + 10);
            assert_eq!(row["decoded"]["transition_sent"], true);
        }),
    ];
    for (name, scene) in scenes {
        assert!(run("100", scene) == run("0", scene), "{name}");
    }
}

/// From outside, a player never sat still in a vehicle that rolls.
#[test]
fn a_player_on_foot_gets_the_wheel_at_once() {
    let mut lab = Lab::at_full_speed("100");
    let there = x(&lab.engine, lab.vehicle);
    lab.asks(lab.who, false, GUN, lab.now + 5);
    walk_to(
        &mut lab.engine,
        [there + 1., FLOOR, LINE_Z + 4.],
        lab.now + 15,
    );
    lab.asks_for_wheel(20);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    assert!(lab.engine.bot_vehicles.pauses.is_empty());
}

#[test]
fn switched_off_the_wheel_changes_hands_in_the_request() {
    let mut lab = Lab::at_full_speed("0");
    let row = lab.asks_for_wheel(10);
    assert_eq!(row["decoded"].get("wheel_pause_ms"), None);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    assert_eq!(lab.granted(lab.who), Some(lab.now + 10));
    lab.ticks(4);
    assert!(lab.pauses().is_empty());
}

#[test]
fn nothing_is_left_for_the_next_match_or_the_next_player_of_that_number() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    lab.engine.clear_bot_world();
    assert_eq!(lab.ended(), (false, "match_ended".into()));
    lab.ticks(4);
    assert_eq!(lab.seat(lab.who), Some(GUN));

    // Somebody else joins with the number, and even sits in the same seat.
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    focus(&mut lab.engine, BYSTANDER);
    let id = lab.actor(lab.who).reservation.id.clone();
    let mut next = lab.engine.peers.remove(&id).unwrap();
    next.reservation.id = "synthetic-reservation-next".into();
    let key = next.reservation.id.clone();
    lab.engine.peers.insert(key, next);
    lab.ticks(4);
    assert_eq!(lab.ended(), (false, "disconnected".into()));
    assert_eq!(lab.seat(lab.who), Some(GUN));
    assert_eq!(lab.poses(lab.who).last().unwrap().0, lab.now);
}

/// The client has not been told of the last 150 ms and shows the vehicle about
/// as far behind again: up to 2.5 m at 9 m/s.
#[test]
fn the_first_report_from_2_5_m_behind_is_accepted_and_the_drive_goes_on() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    lab.ticks(3);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    let left = x(&lab.engine, lab.vehicle);
    // In the lab a first report comes about 200 ms after the wheel; 150 is
    // sooner than any of them.
    let first = lab.now + 150;
    let sequence = lab.actor(lab.who).latest_owner_sequence + 1;
    for n in 0..20u16 {
        let place = ((left - 2.5 + 0.45 * f32::from(n)) * 32.) as u32;
        let profile = lab.engine.wire_profile;
        let report = ground_driver_relay(profile, lab.vehicle, sequence + u32::from(n), place);
        let now = first + 50 * u64::from(n);
        dispatch(&mut lab.engine, &report, now).unwrap();
        let row = records(&lab.engine, "event").pop().unwrap();
        assert_eq!(row["gameplay_denial"], Value::Null, "{n}");
        assert_eq!(x(&lab.engine, lab.vehicle), place as f32 / 32.);
        lab.tick(50);
    }
}

/// Sooner than any client's, such a report can be too far for the time since the
/// wheel. It is left out, and the next one counts.
#[test]
fn a_first_report_that_comes_too_soon_costs_only_itself() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    lab.ticks(3);
    let left = x(&lab.engine, lab.vehicle);
    let place = ((left - 2.5) * 32.) as u32;
    let sequence = lab.actor(lab.who).latest_owner_sequence + 1;
    let too_far = json!("ground_vehicle_owner_pose_out_of_range");
    for (n, ms, denial) in [(0, 50, too_far), (1, 150, Value::Null)] {
        let profile = lab.engine.wire_profile;
        let report = ground_driver_relay(profile, lab.vehicle, sequence + n, place);
        dispatch(&mut lab.engine, &report, lab.now + ms).unwrap();
        let row = records(&lab.engine, "event").pop().unwrap();
        assert_eq!(row["gameplay_denial"], denial, "{ms}");
        assert_eq!(lab.seat(lab.who), Some(WHEEL));
    }
    assert_eq!(x(&lab.engine, lab.vehicle), place as f32 / 32.);
}

/// What the player's client was told of the throttle before the wait counts, not
/// what the bot did with it while the client was told nothing.
#[test]
fn who_drives_on_drives_although_the_bot_has_braked_in_the_wait() {
    let mut lab = Lab::at_full_speed("100");
    lab.asks_for_wheel(10);
    let trip = lab.engine.bot_vehicles.trips.get_mut(&lab.vehicle).unwrap();
    trip.ends = Some("driver_called");
    lab.ticks(3);
    assert_eq!(lab.seat(lab.who), Some(WHEEL));
    let sequence = lab.actor(lab.who).latest_owner_sequence + 1;
    let from = x(&lab.engine, lab.vehicle);
    for n in 0..20u16 {
        let place = ((from + 0.4 * f32::from(n)) * 32.) as u32;
        let profile = lab.engine.wire_profile;
        let report = ground_driver_relay(profile, lab.vehicle, sequence + u32::from(n), place);
        dispatch(&mut lab.engine, &report, lab.now + 10).unwrap();
        lab.tick(50);
    }
    let runtime = lab.engine.ground_runtime.as_ref().unwrap();
    assert!(runtime.get(lab.vehicle).unwrap().was_driven());
}

/// A wheel that was given and an error with it are both told. An earlier
/// denial says nothing of a wheel that was given.
#[test]
fn an_error_is_told_also_when_the_wheel_was_given() {
    use crate::bot_vehicles::wheel_pause::code;
    for given in [true, false] {
        for denial in [None, Some("denied")] {
            assert_eq!(code(given, Some("failed"), denial), Some("failed"));
        }
        assert_eq!(code(given, None, None), None);
    }
    assert_eq!(code(true, None, Some("denied")), None);
    assert_eq!(code(false, None, Some("denied")), Some("denied"));
}
