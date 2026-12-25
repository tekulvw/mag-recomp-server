//! SYNTHETIC gunners who make room for players. Nothing sends a bot to a gun
//! yet, so each test gives it the post itself.
use super::*;
use crate::{
    bot_seats::tests::{
        at, clear_queue, crewmate, fixture, life as bot_life, position, records, turret, world,
    },
    seated_death::tests::{Terminal, decode},
    spawn_progression::dispatch,
    structures::domination_bunker_seat_tests::{
        destroy_hospital as destroy, empty_health, fixture_for_mode, place_exit,
    },
};

const PLAYER: u16 = 0;
/// The first of the other players' indices, above the bots'.
const OTHERS: u16 = 200;
const GUN: SeatIdentity = SeatIdentity::Bunker {
    index: Some(5),
    seat: 0,
};
/// The mount point of hospital 5.
const MOUNT: [f32; 3] = [20., 1.5, 20.];
type World = Engine<Vec<u8>>;

/// Hospital 5 with `bot` at its gun as the post's crew, and the player on foot
/// 20 m away. The queues are empty.
fn manned(game_type: u8) -> (World, u16) {
    let (mut engine, bot) = fixture(game_type);
    walk(&mut engine, 20.);
    man(&mut engine, bot, 900);
    clear_queue(&mut engine);
    (engine, bot)
}

/// Seat `bot` at the gun of hospital 5 and give it the post.
fn man(engine: &mut World, bot: u16, ms: u64) {
    engine.seat_bot(bot, 5, 0, "test", at(ms), 1).unwrap();
    let generation = bot_life(engine, bot);
    engine.bot_crews.man(GUN, Crew { bot, generation });
}

/// Put the active player on foot `distance` metres from the mount point.
pub(crate) fn walk(engine: &mut World, distance: f32) {
    let [x, y, z] = MOUNT;
    let actor = engine.active.as_mut().unwrap();
    assert!(!actor.is_mounted());
    actor.tracking.server_position(
        position([x, y, z + distance]),
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
}

fn message(engine: &mut World, kind: u16, words: &[u32], ms: u64) -> Vec<OutboundMessage> {
    let mut wire = kind.to_be_bytes().to_vec();
    for word in words {
        wire.extend(word.to_be_bytes());
    }
    dispatch(engine, &wire, ms).unwrap()
}

/// The active player asks for `seat` of hospital `index`, from right beside it
/// unless it is seated.
pub(crate) fn board(engine: &mut World, index: u16, seat: u32, ms: u64) -> Vec<OutboundMessage> {
    if !engine.active.as_ref().unwrap().is_mounted() {
        walk(engine, 1.);
    }
    ask(engine, index, seat, ms)
}

fn ask(engine: &mut World, index: u16, seat: u32, ms: u64) -> Vec<OutboundMessage> {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let vehicle = 0x0d00_0000 | u32::from(index);
    let character = 0x0380_0000 | u32::from(player);
    message(engine, 0x0216, &[vehicle, seat, character], ms)
}

/// The active player leaves the seat it is in.
fn leave(engine: &mut World, ms: u64) -> Vec<OutboundMessage> {
    let actor = engine.active.as_ref().unwrap();
    let (index, seat) = player_seat(engine).unwrap();
    let vehicle = 0x0d00_0000 | u32::from(index);
    let character = 0x0380_0000 | u32::from(actor.reservation.player);
    message(
        engine,
        0x0217,
        &[vehicle, u32::from(seat), character, 90],
        ms,
    )
}

pub(crate) fn tick(engine: &mut World, ms: u64) {
    engine.tick_bot_crews(at(ms), 1).unwrap();
}

/// The bot's seat in hospital 5.
pub(crate) fn bot_seat(engine: &World, bot: u16) -> Option<u8> {
    engine.bot_registry.bots[&bot].seat.map(|held| {
        let SeatIdentity::Bunker {
            index: Some(5),
            seat,
        } = held.seat
        else {
            panic!("another seat")
        };
        seat
    })
}

/// The active player's hospital and seat.
pub(crate) fn player_seat(engine: &World) -> Option<(u16, u8)> {
    let actor = engine.active.as_ref().unwrap();
    actor.mounted_bunker.zip(actor.mounted_seat)
}

pub(crate) fn duty(engine: &World) -> Duty {
    let [post] = &engine.bot_crews.posts[..] else {
        panic!("one post")
    };
    post.duty
}

pub(crate) fn yielding(engine: &World) -> bool {
    matches!(duty(engine), Duty::Yielding { .. })
}

/// The time from which another bot may be sent to the gun.
fn open_from(engine: &World) -> Duration {
    let Duty::Open { retry_at } = duty(engine) else {
        panic!("{:?}", duty(engine))
    };
    retry_at
}

/// Another player of the same side, on foot 20 m from the mount point. Returns
/// its reservation.
pub(crate) fn join(engine: &mut World, player: u16) -> String {
    let mut actor = fixture_for_mode(2).active.take().unwrap();
    assert!(!engine.bot_registry.bots.contains_key(&player));
    let id = format!("synthetic-crew-{player}");
    actor.reservation.id = id.clone();
    actor.reservation.player = player;
    engine.peers.insert(actor.reservation.id.clone(), actor);
    let me = engine.active.as_ref().unwrap().reservation.player;
    act_as(engine, player);
    walk(engine, 20.);
    act_as(engine, me);
    id
}

/// Make `player` the active one, whose messages the engine handles.
fn act_as(engine: &mut World, player: u16) {
    let current = engine.active.take().unwrap();
    engine.peers.insert(current.reservation.id.clone(), current);
    let id = engine
        .peers
        .iter()
        .find(|(_, actor)| actor.reservation.player == player)
        .map(|(id, _)| id.clone())
        .unwrap();
    engine.active = engine.peers.remove(&id);
}

/// Everything the active player's client receives now, in order: the direct
/// replies, then its queue.
fn drained(engine: &mut World, replies: Vec<OutboundMessage>) -> Vec<Terminal> {
    let id = engine.active.as_ref().unwrap().reservation.id.clone();
    engine
        .drain_shared(replies, 1)
        .unwrap()
        .iter()
        .filter(|message| message.reservation_id == id)
        .filter_map(|message| {
            decode(
                &protocol::decode_hex(&message.payload_hex),
                engine.wire_profile,
            )
        })
        .collect()
}

/// Where in `order` the bot is out of the gun, and the player is in `seat`.
/// Each update moves one character: decoding fails for any other.
fn left_then_seated(order: &[Terminal], bot: u16, player: u16, seat: u8) -> (usize, usize) {
    let left = order.iter().position(|update| {
        update.character == bot
            && update
                .bunker
                .is_some_and(|(index, _, turret)| (index, turret) == (5, u16::MAX))
    });
    let seated = order.iter().position(|update| {
        update.character == player
            && update
                .state
                .is_some_and(|state| (state.state, state.user_data) == (14, [13, 5, seat]))
    });
    (
        left.expect("the bot moves"),
        seated.expect("the player is seated"),
    )
}

/// The last player request's logged refusal.
fn denial(engine: &World) -> Option<String> {
    let row = records(engine, "event").pop().unwrap();
    row["gameplay_denial"].as_str().map(str::to_owned)
}

/// What a move that does not happen must leave as it was. That it was refused
/// may be remembered.
pub(crate) fn look(engine: &World) -> impl PartialEq + std::fmt::Debug + use<> {
    let bots: Vec<_> = engine
        .bot_registry
        .bots
        .iter()
        .map(|(&index, bot)| (index, bot.seat, bot.health, bot.target.position))
        .collect();
    let players: Vec<_> = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .map(|actor| {
            (
                actor.seat_identity(),
                actor.pending_shared.len(),
                actor.ordered_health_pending,
            )
        })
        .collect();
    let posts: Vec<_> = engine
        .bot_crews
        .posts
        .iter()
        .map(|post| {
            (
                post.seat,
                post.duty,
                post.declined.clone(),
                post.last_player,
            )
        })
        .collect();
    (bots, players, turret(engine, 5).clone(), posts)
}

/// One request, as the client's fields.
struct Request {
    vehicle: u32,
    seat: u32,
    character: u32,
}

/// Its logged refusal, handled by the real event path.
fn refusal(engine: &mut World, request: &Request) -> Option<String> {
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [request.vehicle, request.seat, request.character] {
        wire.extend(word.to_be_bytes());
    }
    let actor = engine.active.as_ref().unwrap();
    let input = events::EventInput {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&wire),
    };
    let decoded =
        event_decode::DecodedEvent::with_profile(&wire, PLAYER, engine.wire_profile, false);
    let replies = engine.handle_event(input, &decoded, at(1000), 1).unwrap();
    assert!(replies.is_empty());
    denial(engine)
}

/// Each step adds one failing condition to those before it, last check first,
/// so the refusal must become the new step's: that fixes the codes' order.
#[test]
fn the_split_admission_rule_keeps_every_code_and_its_order() {
    type Step = fn(&mut World, &mut Request);
    let steps: [(&str, Step); 13] = [
        ("replication_history_limit", |engine, _| {
            engine.maximum_players = 1;
            engine.world_tick_enabled = false;
            let history = &mut engine.active.as_mut().unwrap().replication_history;
            while history.len() < MAX_REPLICATION_HISTORY {
                history.push(Vec::new());
            }
        }),
        (
            "bunker_mount_position_unavailable_or_out_of_range",
            |engine, _| walk(engine, 2.1),
        ),
        ("bunker_seats_full", |engine, _| {
            for seat in 0..12 {
                let id = join(engine, OTHERS + seat);
                let actor = engine.peers.get_mut(&id).unwrap();
                // Seat 12, the one asked for, stays free.
                actor.mounted_bunker = Some(5);
                actor.mounted_seat = Some(seat as u8);
            }
        }),
        ("bunker_seat_occupied", |_, request| request.seat = 11),
        ("must_exit_current_seat", |engine, _| {
            let actor = engine.active.as_mut().unwrap();
            (actor.mounted_bunker, actor.mounted_seat) = (Some(6), Some(3));
        }),
        ("invalid_bunker_seat", |_, request| request.seat = 13),
        ("bunker_turret_authority_unavailable", |engine, request| {
            request.seat = 0;
            let world = engine.bunker_world.as_mut().unwrap();
            world.hospital_turrets.remove(&5).unwrap();
        }),
        ("bunker_mount_side_mismatch", |engine, _| {
            let actor = engine.active.as_mut().unwrap();
            actor.reservation.character.faction += 1;
        }),
        ("bunker_turret_destroyed", |engine, _| wreck(engine)),
        ("bunker_not_operational", |engine, _| destroy(engine, 5)),
        ("bunker_mount_requires_ready_living_actor", |engine, _| {
            engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
        }),
        ("invalid_bunker_mount_target", |_, request| {
            request.vehicle = 0x0d00_0007;
        }),
        ("bunker_mount_not_allowed", |engine, _| {
            engine.round.outcome = Some(match_flow::Outcome {
                winner: 1,
                major: false,
                deadline: Duration::ZERO,
                finalized: true,
            });
        }),
    ];
    let (mut engine, _) = fixture(2);
    walk(&mut engine, 1.);
    let mut request = Request {
        vehicle: 0x0d00_0005,
        seat: 12,
        character: 0x0380_0000,
    };
    for (code, add) in steps {
        add(&mut engine, &mut request);
        assert_eq!(refusal(&mut engine, &request).as_deref(), Some(code));
    }
    // Numbers that are no hospital, seat or character of the sender's, even
    // where their low bits are.
    let (mut engine, _) = fixture(2);
    walk(&mut engine, 1.);
    for (vehicle, seat, character) in [
        (0x0d01_0005, 12, 0x0380_0000),
        (0x0e00_0005, 12, 0x0380_0000),
        (0x0d00_0005, 17, 0x0380_0000),
        (0x0d00_0005, 256, 0x0380_0000),
        (0x0d00_0005, 12, 0x0380_0001),
        (0x0d00_0005, 12, 0),
    ] {
        let request = Request {
            vehicle,
            seat,
            character,
        };
        assert_eq!(
            refusal(&mut engine, &request).as_deref(),
            Some("invalid_bunker_mount_target"),
            "{vehicle:#x} {seat} {character:#x}"
        );
    }
    assert!(!board(&mut engine, 5, 12, 1000).is_empty());
    assert_eq!(
        (denial(&engine), player_seat(&engine)),
        (None, Some((5, 12)))
    );
}

/// The turret of hospital 5 is a wreck; the hospital still stands.
pub(crate) fn wreck(engine: &mut World) {
    empty_health(engine, 5, u32::MAX);
    let hospitals = engine.bunker_world.as_mut().unwrap();
    let [(update, _)] = hospitals
        .advance_domination_hospital_damage_with(at(1000), true)
        .unwrap()[..]
    else {
        panic!("one hospital changed")
    };
    assert!(update.kills_gunner() && !update.kills_occupants());
}

#[test]
fn a_player_boarding_makes_the_bot_yield_and_then_gets_the_gun() {
    for game_type in [1, 2] {
        let (mut engine, bot) = manned(game_type);
        tick(&mut engine, 950);
        assert_eq!(bot_seat(&engine, bot), Some(0), "20 m away");
        // A passenger seat may be had while the bot holds the gun.
        board(&mut engine, 5, 12, 1000);
        assert_eq!(player_seat(&engine), Some((5, 12)));
        assert_eq!(bot_seat(&engine, bot), Some(0));
        tick(&mut engine, 1050);
        assert_eq!(bot_seat(&engine, bot), Some(1));
        assert!(!turret(&engine, 5).has_grant());
        board(&mut engine, 5, 0, 1100);
        assert_eq!(player_seat(&engine), Some((5, 0)));
        assert!(turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
        tick(&mut engine, 1150);
        // Out on foot, and at work again.
        assert_eq!(bot_seat(&engine, bot), None);
        let left = &engine.bot_registry.bots[&bot];
        assert!(left.health > 0 && !left.held_still());
        assert_eq!(player_seat(&engine), Some((5, 0)));
        let moves: Vec<_> = records(&engine, "bot_seat")
            .iter()
            .map(|row| (row["to_seat"].as_u64(), row["reason"].clone()))
            .collect();
        assert_eq!(
            moves,
            [
                (Some(0), json!("test")),
                (Some(1), json!("player_wants_gun")),
                (None, json!("player_took_gun"))
            ]
        );
    }
}

#[test]
fn the_players_grant_waits_behind_the_bots_leaving_update() {
    // The queue orders them in a one-player world too.
    for maximum_players in [1, 8] {
        let (mut engine, bot) = manned(2);
        engine.maximum_players = maximum_players;
        join(&mut engine, OTHERS);
        // No crew tick has seen the player: the request itself makes room.
        let replies = board(&mut engine, 5, 0, 1000);
        assert!(replies.is_empty(), "nothing overtakes the queue");
        assert_eq!(player_seat(&engine), Some((5, 0)));
        assert_eq!(bot_seat(&engine, bot), Some(1));
        let Duty::Yielding { crew, until } = duty(&engine) else {
            panic!("{:?}", duty(&engine))
        };
        assert_eq!((crew.bot, until), (bot, at(11_000)));
        let order = drained(&mut engine, replies);
        let (left, seated) = left_then_seated(&order, bot, PLAYER, 0);
        assert!(left < seated, "{order:?}");
        assert_eq!(order.len(), 2);
        assert_eq!(order[seated].bunker.unwrap().2, PLAYER);
        // The log has the bot's move first, and the grant as a queued one.
        let rows: Vec<Value> = String::from_utf8_lossy(&engine.writer)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let moved = rows
            .iter()
            .rposition(|row| row["op"] == "bot_seat")
            .unwrap();
        let granted = rows.iter().rposition(|row| row["op"] == "event").unwrap();
        assert_eq!(rows[moved]["reason"], "player_took_seat");
        assert!(moved < granted && rows[granted]["ordered_seat"].is_string());
    }
}

#[test]
fn within_five_metres_on_foot_the_bot_yields_and_beyond_it_does_not() {
    type Change = fn(&mut World);
    let cases: [(&str, f32, Change, bool); 9] = [
        ("near", 4.9, |_| {}, true),
        ("far", 5.1, |_| {}, false),
        (
            "of the other side",
            4.9,
            |engine| {
                let actor = engine.active.as_mut().unwrap();
                actor.reservation.character.faction += 1;
            },
            false,
        ),
        (
            "dead",
            4.9,
            |engine| {
                engine.active.as_mut().unwrap().life =
                    CharacterLife::AwaitingRespawn { generation: 1 };
            },
            false,
        ),
        (
            "downed",
            4.9,
            |engine| {
                engine.active.as_mut().unwrap().life = CharacterLife::Incapacitated {
                    generation: 1,
                    downed: incapacitation::Downed {
                        deadline: at(60_000),
                        accumulated_damage_hp: 0.,
                    },
                };
            },
            false,
        ),
        ("at a wrecked turret", 4.9, wreck, false),
        (
            "at a destroyed bunker",
            4.9,
            |engine| destroy(engine, 5),
            false,
        ),
        (
            "in a vehicle",
            4.9,
            |engine| {
                engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
                    vehicle_index: 1,
                    seat: 2,
                });
            },
            false,
        ),
        (
            "aboard another bunker",
            4.9,
            |engine| {
                let actor = engine.active.as_mut().unwrap();
                (actor.mounted_bunker, actor.mounted_seat) = (Some(6), Some(2));
            },
            false,
        ),
    ];
    for (who, distance, change, yields) in cases {
        let (mut engine, bot) = manned(2);
        // Somebody the worker sends updates to.
        join(&mut engine, OTHERS);
        walk(&mut engine, distance);
        change(&mut engine);
        tick(&mut engine, 1000);
        let seat = if yields { Some(1) } else { Some(0) };
        assert_eq!(bot_seat(&engine, bot), seat, "{who}");
        assert_eq!(yielding(&engine), yields, "{who}");
    }
}

/// Tick once a second for `seconds` from `from`, and return whether the bot
/// was at the gun after every tick.
fn stays(engine: &mut World, bot: u16, from: u64, seconds: u64) -> bool {
    (0..=seconds).all(|second| {
        tick(engine, from + 1000 * second);
        bot_seat(engine, bot) == Some(0)
    })
}

#[test]
fn the_bot_returns_after_ten_seconds_and_ignores_the_same_bystander() {
    let (mut engine, bot) = manned(2);
    walk(&mut engine, 4.9);
    tick(&mut engine, 1050);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    // Asking for nothing does not extend it.
    for ms in (1100..11_050).step_by(50) {
        tick(&mut engine, ms);
        assert_eq!(bot_seat(&engine, bot), Some(1), "{ms}");
    }
    tick(&mut engine, 11_050);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    assert!(turret(&engine, 5).bot_grant(bot, bot_life(&engine, bot)));
    assert_eq!(
        records(&engine, "bot_seat").pop().unwrap()["reason"],
        "gun_not_taken"
    );
    assert!(stays(&mut engine, bot, 11_100, 49), "until 60 s");

    // 7.9 m is not away, 8.1 m is.
    walk(&mut engine, 7.9);
    tick(&mut engine, 60_200);
    walk(&mut engine, 4.9);
    assert!(stays(&mut engine, bot, 60_250, 2));
    walk(&mut engine, 8.1);
    tick(&mut engine, 63_000);
    walk(&mut engine, 4.9);
    tick(&mut engine, 63_050);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    assert!(stays(&mut engine, bot, 73_050, 5));

    // Boarding is a change of place, and so is getting out again.
    board(&mut engine, 5, 12, 80_000);
    tick(&mut engine, 80_050);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    leave(&mut engine, 100_000);
    walk(&mut engine, 4.9);
    tick(&mut engine, 100_050);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    assert!(stays(&mut engine, bot, 110_050, 5));

    // A new life of the same player has declined nothing.
    let actor = engine.active.as_mut().unwrap();
    actor.life = CharacterLife::Alive {
        generation: 9,
        health_quarter_points: 400,
    };
    tick(&mut engine, 120_000);
    assert_eq!(bot_seat(&engine, bot), Some(1));
}

/// The active player dies in its seat, or on foot.
fn dies(engine: &mut World) {
    let actor = engine.active.as_mut().unwrap();
    (actor.mounted_bunker, actor.mounted_seat) = (None, None);
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
}

/// Tick every 50 ms from `from` until just before `to`: the bot keeps out of
/// the gun, in `seat`, and nothing is recorded.
fn keeps_off(engine: &mut World, bot: u16, seat: Option<u8>, from: u64, to: u64) {
    let written = engine.writer.len();
    for ms in (from..to).step_by(50) {
        tick(engine, ms);
        assert_eq!(bot_seat(engine, bot), seat, "{ms}");
    }
    assert_eq!(engine.writer.len(), written, "{from} to {to}");
}

/// Lab check L4: a client asks for no seat that is taken, so a bot back at the
/// gun would keep it from a player who sits in the bunker.
#[test]
fn a_bot_keeps_off_the_gun_while_a_player_is_aboard() {
    type Aboard = fn(&mut World);
    let ways: [(&str, Aboard); 2] = [
        ("boards", |engine| {
            board(engine, 5, 12, 1000);
        }),
        ("begins a life there", |engine| {
            due(engine, 1000);
        }),
    ];
    for (how, gets_in) in ways {
        let (mut engine, bot) = manned(2);
        gets_in(&mut engine);
        assert_eq!(player_seat(&engine), Some((5, 12)), "{how}");
        tick(&mut engine, 1050);
        keeps_off(&mut engine, bot, Some(1), 1100, 30_000);
        // Another passenger seat changes nothing.
        board(&mut engine, 5, 11, 30_000);
        assert_eq!(player_seat(&engine), Some((5, 11)), "{how}");
        keeps_off(&mut engine, bot, Some(1), 30_050, 45_000);
        assert!(!turret(&engine, 5).has_grant(), "{how}");
        // The gun is free, so the player's client can ask for it.
        board(&mut engine, 5, 0, 45_000);
        assert_eq!(player_seat(&engine), Some((5, 0)), "{how}");
        assert!(turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
        tick(&mut engine, 45_050);
        assert_eq!(bot_seat(&engine, bot), None, "{how}");
    }
}

#[test]
fn the_bot_returns_once_the_last_player_aboard_is_gone() {
    type Gone = fn(&mut World, u64);
    let gets_out: Gone = |engine, ms| {
        leave(engine, ms);
        walk(engine, 3.);
    };
    let walks_off: Gone = |engine, ms| {
        leave(engine, ms);
        walk(engine, 5.1);
    };
    let is_killed: Gone = |engine, _| dies(engine);
    // When the player is gone, and when the bot is back. The bot gave way at
    // 1050. Whoever gets out has 10 s of their own.
    for (how, gone, at_ms, back) in [
        ("gets out early", gets_out, 5000, 15_050),
        ("gets out late", gets_out, 30_000, 40_050),
        ("walks off early", walks_off, 5000, 11_050),
        ("walks off late", walks_off, 30_000, 30_050),
        ("dies early", is_killed, 5000, 11_050),
        ("dies late", is_killed, 30_000, 30_050),
    ] {
        let (mut engine, bot) = manned(2);
        // Somebody the worker sends updates to.
        join(&mut engine, OTHERS);
        board(&mut engine, 5, 12, 1000);
        tick(&mut engine, 1050);
        keeps_off(&mut engine, bot, Some(1), 1100, at_ms);
        gone(&mut engine, at_ms);
        assert_eq!(player_seat(&engine), None, "{how}");
        keeps_off(&mut engine, bot, Some(1), at_ms + 50, back);
        tick(&mut engine, back);
        assert_eq!(bot_seat(&engine, bot), Some(0), "{how}");
        assert_eq!(
            records(&engine, "bot_seat").pop().unwrap()["reason"],
            "gun_not_taken"
        );
        // Who still stands there has declined; boarding asks for it again.
        assert!(stays(&mut engine, bot, back + 50, 12), "{how}");
        if how == "gets out late" {
            board(&mut engine, 5, 12, 60_000);
            tick(&mut engine, 60_050);
            keeps_off(&mut engine, bot, Some(1), 60_100, 75_000);
        }
    }
}

#[test]
fn one_player_leaving_does_not_bring_the_bot_back_to_another_aboard() {
    let (mut engine, bot) = manned(2);
    join(&mut engine, OTHERS);
    board(&mut engine, 5, 12, 1000);
    act_as(&mut engine, OTHERS);
    board(&mut engine, 5, 11, 1010);
    tick(&mut engine, 1050);
    // B gets out and stays beside the bunker; A sits on.
    keeps_off(&mut engine, bot, Some(1), 1100, 20_000);
    leave(&mut engine, 20_000);
    walk(&mut engine, 3.);
    keeps_off(&mut engine, bot, Some(1), 20_050, 40_000);
    // A dies. B had its 10 s, so nobody keeps the bot from the gun.
    act_as(&mut engine, PLAYER);
    dies(&mut engine);
    tick(&mut engine, 40_000);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    assert!(stays(&mut engine, bot, 40_050, 12));
}

#[test]
fn someone_who_comes_near_while_a_player_is_aboard_has_ten_seconds_too() {
    let (mut engine, bot) = manned(2);
    join(&mut engine, OTHERS);
    board(&mut engine, 5, 12, 1000);
    tick(&mut engine, 1050);
    keeps_off(&mut engine, bot, Some(1), 1100, 20_000);
    act_as(&mut engine, OTHERS);
    walk(&mut engine, 3.);
    keeps_off(&mut engine, bot, Some(1), 20_000, 25_000);
    act_as(&mut engine, PLAYER);
    dies(&mut engine);
    keeps_off(&mut engine, bot, Some(1), 25_000, 30_000);
    tick(&mut engine, 30_000);
    assert_eq!(bot_seat(&engine, bot), Some(0));
}

#[test]
fn a_player_aboard_who_may_not_have_the_gun_does_not_keep_the_bot_off_it() {
    let ready = |engine: &mut World, is: bool| {
        engine.active.as_mut().unwrap().ready_for_updates = is;
    };
    let (mut engine, bot) = manned(2);
    join(&mut engine, OTHERS);
    board(&mut engine, 5, 12, 1000);
    tick(&mut engine, 1050);
    // During the yield the bot's 10 s run on.
    ready(&mut engine, false);
    keeps_off(&mut engine, bot, Some(1), 1100, 11_050);
    tick(&mut engine, 11_050);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    // Entitled again, it is given way to again, and later they are over.
    ready(&mut engine, true);
    tick(&mut engine, 12_000);
    keeps_off(&mut engine, bot, Some(1), 12_050, 30_000);
    ready(&mut engine, false);
    tick(&mut engine, 30_000);
    assert_eq!(bot_seat(&engine, bot), Some(0));

    // Nobody may have a wrecked turret: the bot goes to work.
    ready(&mut engine, true);
    tick(&mut engine, 31_000);
    keeps_off(&mut engine, bot, Some(1), 31_050, 45_000);
    wreck(&mut engine);
    tick(&mut engine, 45_000);
    assert_eq!(bot_seat(&engine, bot), None);
    assert!(engine.bot_registry.bots[&bot].health > 0);
    assert!(matches!(duty(&engine), Duty::Open { .. }));
}

#[test]
fn a_bot_that_had_to_get_out_stays_out_while_players_are_aboard() {
    let (mut engine, bot, _) = full(11, false);
    board(&mut engine, 5, 12, 1000);
    assert_eq!(bot_seat(&engine, bot), None);
    keeps_off(&mut engine, bot, None, 1050, 30_000);
    // It is at work, and the post has no bot, also once a seat is free.
    assert!(matches!(duty(&engine), Duty::Open { .. }));
    leave(&mut engine, 30_000);
    keeps_off(&mut engine, bot, None, 30_050, 45_000);
    assert!(!turret(&engine, 5).has_grant());
}

#[test]
fn a_refused_return_is_forgotten_when_a_player_boards() {
    let (mut engine, bot) = manned(2);
    let client = join(&mut engine, OTHERS);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    let peer = engine.peers.get_mut(&client).unwrap();
    peer.replication_backlogged = true;
    let budget = refused(
        "gun_not_taken",
        "hospital_turret_publication_budget_exceeded",
    );
    for ms in [11_050, 11_100] {
        tick(&mut engine, ms);
    }
    assert_eq!(refusals(&engine), std::slice::from_ref(&budget));
    // It wants no move of its bot while the player is aboard.
    board(&mut engine, 5, 12, 12_000);
    keeps_off(&mut engine, bot, Some(1), 12_050, 30_000);
    dies(&mut engine);
    for ms in [30_000, 30_050] {
        tick(&mut engine, ms);
    }
    assert_eq!(bot_seat(&engine, bot), Some(1));
    assert_eq!(refusals(&engine), [budget.clone(), budget]);
}

/// Review Focus 1
#[test]
fn each_of_several_players_can_take_the_gun() {
    let (mut engine, bot) = manned(2);
    // A sits in the bunker and does not take the gun.
    join(&mut engine, OTHERS);
    board(&mut engine, 5, 12, 1000);
    tick(&mut engine, 1050);
    keeps_off(&mut engine, bot, Some(1), 1100, 18_000);

    // B arrives, boards and takes the gun.
    act_as(&mut engine, OTHERS);
    walk(&mut engine, 3.);
    tick(&mut engine, 18_000);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    board(&mut engine, 5, 0, 19_000);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    tick(&mut engine, 19_050);
    assert_eq!(bot_seat(&engine, bot), None);

    // B leaves for good, and the gun is manned again, which only the lab
    // request does with A aboard. The new crew gives way to A and stays off.
    leave(&mut engine, 25_000);
    walk(&mut engine, 20.);
    tick(&mut engine, 25_050);
    assert_eq!(open_from(&engine), at(25_050));
    man(&mut engine, bot, 26_000);
    tick(&mut engine, 26_050);
    keeps_off(&mut engine, bot, Some(1), 26_100, 43_000);

    // Now A wants it.
    act_as(&mut engine, PLAYER);
    board(&mut engine, 5, 0, 44_000);
    assert_eq!(player_seat(&engine), Some((5, 0)));

    // On foot: A stands at 4 m and has declined, so the bot is at the gun.
    // It still gives way to B.
    let (mut engine, bot) = manned(2);
    join(&mut engine, OTHERS);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    assert!(stays(&mut engine, bot, 11_050, 5));
    act_as(&mut engine, OTHERS);
    walk(&mut engine, 3.);
    tick(&mut engine, 17_000);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    board(&mut engine, 5, 0, 18_000);
    assert_eq!(player_seat(&engine), Some((5, 0)));
}

/// Review Focus 2
#[test]
fn a_request_just_after_the_bot_returned_still_wins() {
    let (mut engine, bot) = manned(2);
    walk(&mut engine, 4.9);
    tick(&mut engine, 1050);
    tick(&mut engine, 11_050);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    clear_queue(&mut engine);
    let replies = board(&mut engine, 5, 0, 11_051);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    assert!(turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
    assert_ne!(bot_seat(&engine, bot), Some(0));
    let order = drained(&mut engine, replies);
    let (left, seated) = left_then_seated(&order, bot, PLAYER, 0);
    assert!(left < seated, "{order:?}");
    tick(&mut engine, 11_100);
    assert_eq!(bot_seat(&engine, bot), None);
    assert_eq!(player_seat(&engine), Some((5, 0)));
}

/// Hospital 5 with `players` other players in its seats from 1 up, the post's
/// bot at the gun and, with `passenger`, another bot in seat 12.
fn full(players: u16, passenger: bool) -> (World, u16, Option<u16>) {
    let (mut engine, bot) = manned(2);
    for seat in 1..=players {
        let id = join(&mut engine, OTHERS + seat);
        let actor = engine.peers.get_mut(&id).unwrap();
        actor.mounted_bunker = Some(5);
        actor.mounted_seat = Some(seat as u8);
    }
    let mate = passenger.then(|| {
        let mate = crewmate(&mut engine, bot);
        engine.seat_bot(mate, 5, 12, "test", at(950), 1).unwrap();
        mate
    });
    clear_queue(&mut engine);
    assert_eq!(engine.bunker_occupants(5, Count::Everyone).count(), 12);
    (engine, bot, mate)
}

/// The active player's life is due at hospital 5, and its client says so.
fn due(engine: &mut World, ms: u64) -> Vec<OutboundMessage> {
    let actor = engine.active.as_mut().unwrap();
    actor.squad_spawn = 1;
    actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: 1,
    });
    actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
    actor.pending_spawn_deadline = Some(at(ms));
    actor.round_scores = Some([111, 222].into());
    let mut replies = Vec::new();
    for step in 0..8 {
        let header = replication::UpdateHeader {
            sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: ms as u32 + step,
        };
        let wire = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        replies.extend(dispatch(engine, &wire, ms + u64::from(step)).unwrap());
        if engine.active.as_ref().unwrap().life.is_alive() {
            break;
        }
    }
    replies
}

#[test]
fn a_full_bunker_gives_a_bots_place_to_a_player() {
    // A free seat, but no place: the passenger goes, not the gunner.
    let (mut engine, bot, mate) = full(10, true);
    let mate = mate.unwrap();
    let replies = board(&mut engine, 5, 11, 1000);
    assert_eq!(player_seat(&engine), Some((5, 11)));
    assert_eq!(
        (bot_seat(&engine, bot), bot_seat(&engine, mate)),
        (Some(0), None)
    );
    assert!(engine.bot_registry.bots[&mate].health > 0);
    assert!(matches!(duty(&engine), Duty::Manned(_)));
    let order = drained(&mut engine, replies);
    let (left, seated) = left_then_seated_beside(&order, mate, 11);
    assert!(left < seated, "{order:?}");

    // The seat of the passenger bot itself.
    let (mut engine, bot, mate) = full(10, true);
    board(&mut engine, 5, 12, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    assert_eq!(bot_seat(&engine, bot), Some(0));
    assert_eq!(bot_seat(&engine, mate.unwrap()), None);

    // Only the gunner is left to go, and there is no seat for it to stay in.
    for seat in [12, 0] {
        let (mut engine, bot, _) = full(11, false);
        board(&mut engine, 5, seat, 1000);
        assert_eq!(player_seat(&engine), Some((5, seat as u8)));
        assert_eq!(bot_seat(&engine, bot), None, "seat {seat}");
        assert!(engine.bot_registry.bots[&bot].health > 0);
        assert!(yielding(&engine), "seat {seat}");
        // Its yield ends with it on foot: the post is open.
        tick(&mut engine, 1050);
        tick(&mut engine, 11_050);
        assert!(matches!(duty(&engine), Duty::Open { .. }), "seat {seat}");
    }
}

/// A player who only changes seat needs no place, so the gunner may stay.
#[test]
fn in_a_full_bunker_a_passenger_who_takes_the_gun_changes_places_with_the_bot() {
    let (mut engine, bot) = manned(2);
    board(&mut engine, 5, 12, 950);
    for seat in 1..=10 {
        let id = join(&mut engine, OTHERS + seat);
        let actor = engine.peers.get_mut(&id).unwrap();
        actor.mounted_bunker = Some(5);
        actor.mounted_seat = Some(seat as u8);
    }
    assert_eq!(engine.bunker_occupants(5, Count::Everyone).count(), 12);
    board(&mut engine, 5, 0, 1000);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    assert_eq!(bot_seat(&engine, bot), Some(11));
}

/// As [`left_then_seated`], for a passenger bot: the gun keeps its owner.
fn left_then_seated_beside(order: &[Terminal], bot: u16, seat: u8) -> (usize, usize) {
    let left = order
        .iter()
        .position(|update| update.character == bot && update.state.unwrap().state == 1);
    let seated = order.iter().position(|update| {
        update.character == PLAYER
            && update
                .state
                .is_some_and(|state| (state.state, state.user_data) == (14, [13, 5, seat]))
    });
    (
        left.expect("the bot leaves"),
        seated.expect("the player is seated"),
    )
}

#[test]
fn a_due_life_gets_a_bots_place_and_counts_as_boarding() {
    let (mut engine, bot, mate) = full(10, true);
    let mate = mate.unwrap();
    let replies = due(&mut engine, 1000);
    // The highest free seat: the one the bot just left.
    assert_eq!(player_seat(&engine), Some((5, 12)));
    assert_eq!(
        (bot_seat(&engine, bot), bot_seat(&engine, mate)),
        (Some(0), None)
    );
    assert!(
        records(&engine, "event")
            .iter()
            .all(|row| row["spawn_fallback"].is_null())
    );
    // The new life waits in the queue behind the update that frees its seat.
    let actor = engine.active.as_ref().unwrap();
    let spawn = actor.spawn_delta.as_ref().unwrap();
    let queued = |found: &dyn Fn(&Vec<u8>) -> bool| actor.pending_shared.iter().position(found);
    let left = queued(&|wire| {
        decode(wire, engine.wire_profile).is_some_and(|update| update.character == mate)
    });
    assert!(left.is_some() && left < queued(&|wire| wire == spawn));
    let spawn = protocol::encode_hex(spawn);
    assert!(replies.iter().all(|reply| reply.payload_hex != spawn));
    assert!(actor.seat_update_waiting());
    // It wants the gun like anyone who boards. The bunker is full, but every
    // move inside it stays possible: seat 11 is free.
    tick(&mut engine, 1050);
    assert_eq!(bot_seat(&engine, bot), Some(11));

    // With no passenger bot the gunner goes.
    let (mut engine, bot, _) = full(11, false);
    due(&mut engine, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    assert_eq!(bot_seat(&engine, bot), None);

    // A bunker with room moves nobody.
    let (mut engine, bot) = manned(2);
    due(&mut engine, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    assert_eq!(bot_seat(&engine, bot), Some(0));
}

#[test]
fn a_life_that_would_not_start_in_the_bunker_moves_no_bot() {
    type Change = fn(&mut World);
    let cases: [(&str, Change); 3] = [
        ("not due yet", |engine| {
            engine.active.as_mut().unwrap().pending_spawn_deadline = Some(at(9000));
        }),
        ("another point", |engine| {
            let actor = engine.active.as_mut().unwrap();
            actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
                spawn_point_index: 2,
            });
        }),
        ("a destroyed bunker", |engine| destroy(engine, 5)),
    ];
    for (why, change) in cases {
        let (mut engine, _, _) = full(10, true);
        let actor = engine.active.as_mut().unwrap();
        actor.squad_spawn = 1;
        actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
        actor.pending_spawn_deadline = Some(at(1000));
        change(&mut engine);
        let before = look(&engine);
        let header = replication::UpdateHeader {
            sequence: 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: 1000,
        };
        let wire = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        let decoded =
            event_decode::DecodedEvent::with_profile(&wire, PLAYER, engine.wire_profile, false);
        engine
            .make_room_for_player(&decoded, true, at(1000), 1)
            .unwrap();
        assert_eq!(look(&engine), before, "{why}");
    }
}

#[test]
fn a_request_that_would_fail_anyway_does_not_move_the_bot() {
    type Change = fn(&mut World);
    let cases: [(&str, u16, u32, Change, &str); 7] = [
        (
            "out of range",
            5,
            0,
            |engine| walk(engine, 2.1),
            "bunker_seat_occupied",
        ),
        (
            "wrong side",
            5,
            0,
            |engine| {
                let actor = engine.active.as_mut().unwrap();
                actor.reservation.character.faction += 1;
            },
            "bunker_mount_side_mismatch",
        ),
        ("no such seat", 5, 13, |_| {}, "invalid_bunker_seat"),
        (
            "in another bunker",
            5,
            0,
            |engine| {
                let actor = engine.active.as_mut().unwrap();
                (actor.mounted_bunker, actor.mounted_seat) = (Some(6), Some(2));
            },
            "must_exit_current_seat",
        ),
        (
            "dead",
            5,
            0,
            |engine| {
                engine.active.as_mut().unwrap().life =
                    CharacterLife::AwaitingRespawn { generation: 1 };
            },
            "bunker_mount_requires_ready_living_actor",
        ),
        (
            "a player's seat",
            5,
            3,
            |engine| {
                let id = join(engine, OTHERS);
                let actor = engine.peers.get_mut(&id).unwrap();
                (actor.mounted_bunker, actor.mounted_seat) = (Some(5), Some(3));
            },
            "bunker_seat_occupied",
        ),
        (
            // The grant could not be sent to everyone after the bot's update.
            "a client with one place left in its queue",
            5,
            0,
            |engine| {
                let id = join(engine, OTHERS);
                let actor = engine.peers.get_mut(&id).unwrap();
                actor.shared_queue_limit = 4;
                actor.pending_shared.clear();
                for _ in 0..3 {
                    actor.queue_shared(Vec::new());
                }
            },
            "bunker_seat_occupied",
        ),
    ];
    for (why, index, seat, change, code) in cases {
        let (mut engine, _) = manned(2);
        walk(&mut engine, 1.);
        change(&mut engine);
        let before = look(&engine);
        assert!(ask(&mut engine, index, seat, 1000).is_empty(), "{why}");
        assert_eq!(denial(&engine).as_deref(), Some(code), "{why}");
        assert_eq!(look(&engine), before, "{why}");
    }
    // Eleven players and a gunner, and a twelfth who is too far away.
    let (mut engine, _, _) = full(11, false);
    walk(&mut engine, 2.1);
    let before = look(&engine);
    assert!(ask(&mut engine, 5, 12, 1000).is_empty());
    assert_eq!(denial(&engine).as_deref(), Some("bunker_seats_full"));
    assert_eq!(look(&engine), before);
}

#[test]
fn with_the_switch_off_a_request_moves_nobody() {
    let (mut engine, bot) = manned(2);
    let on = engine.v212.take();
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret"), None, None)
            .unwrap(),
    ));
    walk(&mut engine, 1.);
    let before = look(&engine);
    tick(&mut engine, 1000);
    ask(&mut engine, 5, 0, 1050);
    assert_eq!(denial(&engine).as_deref(), Some("bunker_seat_occupied"));
    assert_eq!(look(&engine), before);
    engine.v212 = on;
    ask(&mut engine, 5, 0, 1100);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    assert_eq!(bot_seat(&engine, bot), Some(1));
}

#[test]
fn a_yielding_bot_stays_out_when_a_player_took_the_gun() {
    // The player stays beside the gun after leaving it, or walks away.
    for (stops_at, due) in [(7.9, 70_050), (8.1, 62_000)] {
        let (mut engine, bot) = manned(2);
        board(&mut engine, 5, 12, 1000);
        tick(&mut engine, 1050);
        board(&mut engine, 5, 0, 1100);
        for ms in [1150, 11_050, 30_000, 60_000] {
            tick(&mut engine, ms);
            assert_eq!(bot_seat(&engine, bot), None);
            assert!(open_from(&engine) > at(ms + 1_000_000), "while it is held");
        }
        leave(&mut engine, 60_010);
        assert_eq!(player_seat(&engine), None);
        tick(&mut engine, 60_050);
        assert_eq!(open_from(&engine), at(70_050));
        walk(&mut engine, stops_at);
        tick(&mut engine, 62_000);
        assert_eq!(open_from(&engine), at(due), "{stops_at} m");
        tick(&mut engine, 70_050);
        assert_eq!(open_from(&engine), at(due), "{stops_at} m");
        assert_eq!(bot_seat(&engine, bot), None, "nothing sends it back");
        // It is over: the same player no longer holds the post up.
        assert_eq!(engine.bot_crews.posts[0].last_player, None);
    }
    // A player who moves to a passenger seat has left the gun, but is not away.
    let (mut engine, _) = manned(2);
    board(&mut engine, 5, 0, 1000);
    tick(&mut engine, 1050);
    board(&mut engine, 5, 12, 2000);
    tick(&mut engine, 2050);
    assert_eq!(open_from(&engine), at(12_050));
}

#[test]
fn a_dismount_works_in_every_state_of_a_post() {
    // The player's seat, the moment it leaves and the post's state then.
    type State = fn(Duty) -> bool;
    let open: State = |duty| matches!(duty, Duty::Open { .. });
    let manned_state: State = |duty| matches!(duty, Duty::Manned(_));
    let yielding_state: State = |duty| matches!(duty, Duty::Yielding { .. });
    for (seat, ticks, state) in [
        (12, &[][..], manned_state),
        (12, &[1050][..], yielding_state),
        (12, &[1050, 11_050][..], manned_state),
        (0, &[][..], yielding_state),
        (0, &[1050][..], open),
    ] {
        let (mut engine, _) = manned(2);
        board(&mut engine, 5, seat, 1000);
        assert_eq!(player_seat(&engine), Some((5, seat as u8)));
        for &ms in ticks {
            tick(&mut engine, ms);
        }
        assert!(state(duty(&engine)), "seat {seat} {:?}", duty(&engine));
        leave(&mut engine, 20_000);
        assert_eq!(denial(&engine), None);
        assert_eq!(player_seat(&engine), None);
        assert!(!turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
    }
    // A passenger beside another player's gun: the post is open.
    let (mut engine, _) = manned(2);
    join(&mut engine, OTHERS);
    board(&mut engine, 5, 12, 1000);
    act_as(&mut engine, OTHERS);
    board(&mut engine, 5, 0, 1010);
    tick(&mut engine, 1050);
    act_as(&mut engine, PLAYER);
    assert!(open(duty(&engine)));
    leave(&mut engine, 5000);
    assert_eq!((denial(&engine), player_seat(&engine)), (None, None));
}

/// The player's request for `seat` of hospital 5, which may fail.
fn request_seat(engine: &mut World, seat: u32) -> Result<(), &'static str> {
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [0x0d00_0005, seat, 0x0380_0000] {
        wire.extend(word.to_be_bytes());
    }
    dispatch(engine, &wire, 11_050).map(|_| ())
}

#[test]
fn a_refused_record_changes_no_seat_grant_post_or_queue() {
    type Prepare = fn() -> World;
    type Act = fn(&mut World) -> Result<(), &'static str>;
    let cases: [(&str, Prepare, Act); 5] = [
        (
            "yielding",
            || {
                let (mut engine, _) = manned(2);
                walk(&mut engine, 4.);
                engine
            },
            |engine| engine.tick_bot_crews(at(11_050), 1),
        ),
        (
            "returning",
            || {
                let (mut engine, _) = manned(2);
                walk(&mut engine, 4.);
                tick(&mut engine, 1050);
                engine
            },
            |engine| engine.tick_bot_crews(at(11_050), 1),
        ),
        (
            "leaving",
            || {
                let (mut engine, _) = manned(2);
                board(&mut engine, 5, 0, 1000);
                engine
            },
            |engine| engine.tick_bot_crews(at(11_050), 1),
        ),
        (
            "asked for the gun",
            || {
                let (mut engine, _) = manned(2);
                walk(&mut engine, 1.);
                engine
            },
            |engine| request_seat(engine, 0),
        ),
        (
            "asked for a place",
            || {
                let (mut engine, _, _) = full(10, true);
                walk(&mut engine, 1.);
                engine
            },
            |engine| request_seat(engine, 11),
        ),
    ];
    for (what, prepare, act) in cases {
        let mut engine = prepare();
        let before = look(&engine);
        engine.max_log = 0;
        assert_eq!(act(&mut engine), Err("log_limit_reached"), "{what}");
        assert_eq!(look(&engine), before, "{what}");
        // The same step does move the bot when it can be recorded.
        let mut engine = prepare();
        act(&mut engine).unwrap();
        assert_ne!(look(&engine), before, "{what}");
    }
}

#[test]
fn a_post_whose_bot_is_gone_is_open() {
    type Loss = fn(&mut World, u16);
    let losses: [(&str, Loss); 4] = [
        ("dead", |engine, bot| {
            let generation = bot_life(engine, bot);
            let dead = replication::CharacterDamage {
                health_quarter_points: 0,
                ..bot_registry::initial_damage()
            };
            engine
                .commit_bot_damage(bot, generation, dead, at(2000))
                .unwrap();
        }),
        ("removed", |engine, bot| {
            engine.release_bot_seat(bot, at(2000)).unwrap();
            engine.bot_registry.bots.remove(&bot).unwrap();
        }),
        ("in its next life", |engine, bot| {
            engine.release_bot_seat(bot, at(2000)).unwrap();
            let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
            held.target.runtime.as_mut().unwrap().generation += 1;
        }),
        ("reset", |engine, _| engine.clear_seated_bots()),
    ];
    for (why, lose) in losses {
        let (mut engine, bot) = manned(2);
        lose(&mut engine, bot);
        tick(&mut engine, 2050);
        assert_eq!(open_from(&engine), at(2050), "{why}");
        // While it yields, the gun is still left to the player until the end.
        let (mut engine, bot) = manned(2);
        walk(&mut engine, 4.);
        tick(&mut engine, 1050);
        lose(&mut engine, bot);
        for ms in [2050, 11_050, 20_000] {
            tick(&mut engine, ms);
            assert_eq!(open_from(&engine), at(11_050), "{why}");
            assert!(!turret(&engine, 5).has_grant(), "{why}");
        }
    }
}

#[test]
fn with_no_clear_place_beside_the_bunker_the_bot_is_gone_and_the_player_has_the_gun() {
    let (mut engine, bot) = manned(2);
    board(&mut engine, 5, 0, 1000);
    engine.collision_world = Some(world(engine.map_name(), &[[10., 10., 34., 34.]]));
    tick(&mut engine, 1050);
    let removed = &engine.bot_registry.bots[&bot];
    assert_eq!((removed.health, removed.seat), (0, None));
    assert_eq!(player_seat(&engine), Some((5, 0)));
    assert!(turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
    tick(&mut engine, 1100);
    assert!(matches!(duty(&engine), Duty::Open { .. }));
}

#[test]
fn a_gun_with_no_grants_left_for_bots_is_left_alone_until_the_turret_resets() {
    let (mut engine, bot) = manned(2);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    let set = |engine: &mut World, change: &dyn Fn(&mut hospital_turrets::Runtime)| {
        let world = engine.bunker_world.as_mut().unwrap();
        change(world.hospital_turrets.get_mut(&5).unwrap());
    };
    set(&mut engine, &|turret| {
        while let Ok((mut next, _)) = turret.mount_bot(1, 1) {
            next.revoke();
            *turret = next;
        }
    });
    tick(&mut engine, 11_050);
    // It cannot go back, so it goes to work instead of sitting there.
    assert_eq!(bot_seat(&engine, bot), None);
    assert!(engine.bot_registry.bots[&bot].health > 0);
    for ms in [11_050, 100_000, 3_600_000] {
        tick(&mut engine, ms);
        assert_eq!(open_from(&engine), NEVER);
    }
    // Not even after a player has had the gun.
    board(&mut engine, 5, 0, 3_600_100);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    tick(&mut engine, 3_600_150);
    leave(&mut engine, 3_600_200);
    tick(&mut engine, 3_700_000);
    assert_eq!(open_from(&engine), NEVER);
    set(&mut engine, &|turret| turret.reset());
    tick(&mut engine, 3_800_000);
    assert!(open_from(&engine) <= at(3_810_000));
}

#[test]
fn a_return_that_must_wait_is_tried_again() {
    let (mut engine, bot) = manned(2);
    let client = join(&mut engine, OTHERS);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    // The turret's inventory cannot reach a backlogged client.
    engine
        .peers
        .get_mut(&client)
        .unwrap()
        .replication_backlogged = true;
    for ms in [11_050, 11_100] {
        tick(&mut engine, ms);
        assert_eq!(bot_seat(&engine, bot), Some(1));
        assert!(matches!(duty(&engine), Duty::Manned(_)));
    }
    engine.peers.remove(&client);
    tick(&mut engine, 11_150);
    assert_eq!(bot_seat(&engine, bot), Some(0));
}

#[test]
fn a_turret_wrecked_during_a_yield_sends_the_bot_back_to_work() {
    let (mut engine, bot) = manned(2);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    wreck(&mut engine);
    tick(&mut engine, 11_050);
    assert_eq!(bot_seat(&engine, bot), None);
    assert!(engine.bot_registry.bots[&bot].health > 0);
    assert!(!turret(&engine, 5).has_grant());
    assert!(matches!(duty(&engine), Duty::Open { .. }));
}

#[test]
fn posts_wait_until_a_client_is_ready() {
    let (mut engine, _) = manned(2);
    walk(&mut engine, 4.);
    let before = look(&engine);
    engine.active.as_mut().unwrap().ready_for_updates = false;
    tick(&mut engine, 1000);
    assert_eq!(look(&engine), before);
}

#[test]
fn a_world_tick_runs_the_posts() {
    let (mut engine, bot) = manned(2);
    engine.enable_world_ticks();
    engine.enable_tick_timing();
    walk(&mut engine, 4.);
    engine.active.as_mut().unwrap().last_event = at(1000);
    let response = engine.tick_world(at(1000), 1, "synthetic-crew".into());
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    let timing = engine.take_tick_timing().unwrap();
    let crews = timing.get(tick_timing::Phase::BotsCrews);
    assert!(crews > Duration::ZERO && crews <= timing.get(tick_timing::Phase::Bots));
}

/// The match has a result; players may still move about for a while.
fn end_match(engine: &mut World) {
    engine.match_terminal = Some(match_flow::MatchTerminal {
        world_id: 1,
        match_id: "synthetic-match".into(),
        reason: "synthetic".into(),
        reservation_ids: Vec::new(),
    });
}

#[test]
fn once_the_match_has_ended_no_post_moves_its_bot() {
    type Prepare = fn(&mut World);
    let cases: [(&str, Prepare); 3] = [
        ("a player comes near", |engine| walk(engine, 4.)),
        ("the yield is over", |engine| {
            walk(engine, 4.);
            tick(engine, 1050);
        }),
        ("a player has the gun, and no place to stand", |engine| {
            board(engine, 5, 0, 1000);
            engine.collision_world = Some(world(engine.map_name(), &[[10., 10., 34., 34.]]));
        }),
    ];
    for (what, prepare) in cases {
        let (mut engine, _) = manned(2);
        prepare(&mut engine);
        let playing = look(&engine);
        end_match(&mut engine);
        let written = engine.writer.len();
        for ms in [11_050, 60_000] {
            tick(&mut engine, ms);
        }
        assert_eq!(look(&engine), playing, "{what}");
        assert_eq!(engine.writer.len(), written, "{what}");
        // The match is all that stopped it.
        engine.match_terminal = None;
        tick(&mut engine, 60_050);
        assert_ne!(look(&engine), playing, "{what}");
    }
}

/// (reason, code) of every refused move.
fn refusals(engine: &World) -> Vec<(String, String)> {
    records(engine, "bot_seat_refused")
        .iter()
        .map(|row| {
            let text = |key: &str| row[key].as_str().unwrap().to_owned();
            (text("reason"), text("code"))
        })
        .collect()
}

fn refused(reason: &str, code: &str) -> (String, String) {
    (reason.to_owned(), code.to_owned())
}

/// The bot can leave hospital 5 nowhere, or it can again. Only positions no
/// real hospital or bot has can do this: any other bot leaves, dead or alive.
fn block_exit(engine: &mut World, bot: u16, blocked: bool) {
    let [x, y, z] = MOUNT;
    let x = if blocked { 5000. } else { x };
    place_exit(engine, 5, [x, y, z]);
    let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
    held.target.position.x = x;
}

#[test]
fn a_return_that_is_refused_is_recorded_once_until_something_changes() {
    let backlog = |engine: &mut World, client: &str, on| {
        let peer = engine.peers.get_mut(client).unwrap();
        peer.replication_backlogged = on;
    };
    let (mut engine, bot) = manned(2);
    let client = join(&mut engine, OTHERS);
    walk(&mut engine, 4.);
    tick(&mut engine, 1050);
    backlog(&mut engine, &client, true);
    for ms in (11_050..12_000).step_by(50) {
        tick(&mut engine, ms);
    }
    let budget = refused(
        "gun_not_taken",
        "hospital_turret_publication_budget_exceeded",
    );
    assert_eq!(refusals(&engine), std::slice::from_ref(&budget));
    let row = records(&engine, "bot_seat_refused").pop().unwrap();
    assert_eq!(
        row,
        json!({"op":"bot_seat_refused","timestamp_ms":11_050,"object_index":bot,
            "generation":bot_life(&engine, bot),"bunker_index":5,"from_seat":1,"to_seat":0,
            "reason":"gun_not_taken","code":"hospital_turret_publication_budget_exceeded",
            "sequence":row["sequence"],"unix_seconds":1})
    );
    // It goes back, yields to the player's next approach, and is held up anew.
    backlog(&mut engine, &client, false);
    tick(&mut engine, 12_000);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    walk(&mut engine, 9.);
    tick(&mut engine, 12_050);
    walk(&mut engine, 4.);
    tick(&mut engine, 12_100);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    backlog(&mut engine, &client, true);
    for ms in [22_100, 22_150] {
        tick(&mut engine, ms);
    }
    assert_eq!(refusals(&engine), [budget.clone(), budget]);
}

#[test]
fn a_bot_that_cannot_give_way_is_recorded_once_per_code() {
    // A player has the gun, and the bot cannot leave its passenger seat.
    let (mut engine, bot) = manned(2);
    board(&mut engine, 5, 0, 1000);
    block_exit(&mut engine, bot, true);
    for ms in (1050..2000).step_by(50) {
        tick(&mut engine, ms);
    }
    assert_eq!(bot_seat(&engine, bot), Some(1));
    let no_exit = "bot_seat_exit_unavailable";
    assert_eq!(refusals(&engine), [refused("player_took_gun", no_exit)]);
    let row = records(&engine, "bot_seat_refused").pop().unwrap();
    assert_eq!(
        (&row["from_seat"], &row["to_seat"]),
        (&json!(1), &json!(null))
    );
    block_exit(&mut engine, bot, false);
    tick(&mut engine, 2000);
    assert_eq!(bot_seat(&engine, bot), None);
    assert_eq!(refusals(&engine).len(), 1);

    // The bunker is full, so the gunner could only leave: the same player
    // comes, goes and comes back.
    let (mut engine, bot, _) = full(11, false);
    block_exit(&mut engine, bot, true);
    for id in engine.peers.values_mut() {
        // Nobody aboard may have the gun.
        id.ready_for_updates = false;
    }
    let wanted = refused("player_wants_gun", no_exit);
    for (distance, count) in [(4., 1), (20., 1), (4., 2)] {
        walk(&mut engine, distance);
        for ms in [1000, 1050] {
            tick(&mut engine, ms);
        }
        assert_eq!(refusals(&engine), vec![wanted.clone(); count]);
    }
    assert_eq!(bot_seat(&engine, bot), Some(0));
    // Asking for the seat is refused for the same reason: nothing new.
    walk(&mut engine, 1.);
    ask(&mut engine, 5, 0, 1100);
    assert_eq!(denial(&engine).as_deref(), Some("bunker_seat_occupied"));
    assert_eq!(refusals(&engine).len(), 2);
}

#[test]
fn a_request_a_bot_cannot_make_room_for_is_recorded() {
    // A client's queue has no room for the bot's update and the grant.
    let (mut engine, bot) = manned(2);
    let id = join(&mut engine, OTHERS);
    let peer = engine.peers.get_mut(&id).unwrap();
    peer.shared_queue_limit = 4;
    peer.pending_shared.clear();
    for _ in 0..3 {
        peer.queue_shared(Vec::new());
    }
    walk(&mut engine, 1.);
    for ms in [1000, 1010] {
        ask(&mut engine, 5, 0, ms);
        assert_eq!(denial(&engine).as_deref(), Some("bunker_seat_occupied"));
    }
    assert_eq!(bot_seat(&engine, bot), Some(0));
    let budget = "hospital_turret_publication_budget_exceeded";
    assert_eq!(refusals(&engine), [refused("player_took_seat", budget)]);
}

#[test]
fn a_refused_refusal_record_changes_nothing() {
    let (mut engine, bot) = manned(2);
    board(&mut engine, 5, 0, 1000);
    block_exit(&mut engine, bot, true);
    let before = (look(&engine), engine.bot_crews.clone());
    let limit = engine.max_log;
    engine.max_log = 0;
    assert_eq!(engine.tick_bot_crews(at(1050), 1), Err("log_limit_reached"));
    assert_eq!((look(&engine), engine.bot_crews.clone()), before);
    // It is still to be recorded.
    engine.max_log = limit;
    engine.failed = false;
    tick(&mut engine, 1100);
    assert_eq!(refusals(&engine).len(), 1);
}

#[test]
fn a_life_that_starts_aboard_waits_behind_a_bots_queued_exit() {
    // The bot left before the life was due, so nobody has to make room.
    let (mut engine, _, mate) = full(10, true);
    let mate = mate.unwrap();
    engine.unseat_bot(mate, "test", at(990), 1).unwrap();
    assert!(!engine.active.as_ref().unwrap().ordered_health_pending);
    let replies = due(&mut engine, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    let actor = engine.active.as_ref().unwrap();
    let spawn = actor.spawn_delta.as_ref().unwrap();
    let left = actor.pending_shared.iter().position(|wire| {
        decode(wire, engine.wire_profile).is_some_and(|update| update.character == mate)
    });
    let spawned = actor.pending_shared.iter().position(|wire| wire == spawn);
    assert!(left.is_some() && left < spawned, "{left:?} {spawned:?}");
    let hex = protocol::encode_hex(spawn);
    assert!(replies.iter().all(|reply| reply.payload_hex != hex));
    // Its health and its seat changes wait for it in turn.
    assert!(actor.seat_update_waiting() && actor.ordered_health_pending);

    // Without crews no bot sits there, and the life goes out at once.
    let (mut engine, _) = fixture(2);
    engine.v212 = None;
    let actor = engine.active.as_mut().unwrap();
    actor.queue_shared(vec![0]);
    let replies = due(&mut engine, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    let actor = engine.active.as_ref().unwrap();
    let hex = protocol::encode_hex(actor.spawn_delta.as_ref().unwrap());
    assert!(replies.iter().any(|reply| reply.payload_hex == hex));
}

#[test]
fn only_an_update_that_can_start_the_life_moves_a_bot() {
    // (transport, client index, NAK, object mask)
    let mut moved = Vec::new();
    for (why, (transport, client_index, nak_sequence, object_type_mask)) in [
        ("over TCP", (Transport::Tcp, 0, 0, 0)),
        ("another client's", (Transport::Udp, 1, 0, 0)),
        ("asks for a resend", (Transport::Udp, 0, 1, 0)),
        ("unreadable", (Transport::Udp, 0, 0, 1 << 9)),
        ("starts it", (Transport::Udp, 0, 0, 0)),
    ] {
        let (mut engine, _, mate) = full(10, true);
        let actor = engine.active.as_mut().unwrap();
        actor.squad_spawn = 1;
        actor.life = CharacterLife::AwaitingRespawn { generation: 1 };
        actor.pending_spawn_deadline = Some(at(1000));
        let header = replication::UpdateHeader {
            sequence: actor.latest_owner_sequence + 1,
            nak_sequence,
            client_index,
            object_type_mask,
            timestamp_ms: 1000,
        };
        let input = events::EventInput {
            reservation_id: actor.reservation.id.clone(),
            world_id: actor.reservation.world,
            player_id: PLAYER,
            transport,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: String::new(),
        };
        let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
        header.encode(&mut bits).unwrap();
        if object_type_mask != 0 {
            // It has an object of a type no client may report.
            bits.write(1, 1).unwrap();
        }
        let wire = bits.finish();
        let decoded =
            event_decode::DecodedEvent::with_profile(&wire, PLAYER, engine.wire_profile, false);
        // Whatever the update itself is answered with.
        let _ = engine.handle_event(input, &decoded, at(1000), 1);
        if bot_seat(&engine, mate.unwrap()).is_none() {
            moved.push(why);
        }
    }
    assert_eq!(moved, ["starts it"]);
}

#[test]
fn every_client_sees_the_bot_leave_before_the_player_sits_down() {
    let (mut engine, bot) = manned(2);
    let ready = join(&mut engine, OTHERS);
    let loading = join(&mut engine, OTHERS + 1);
    engine.bot_registry.known_for_test(&ready).insert(bot);
    engine.bot_registry.known_for_test(&loading).insert(bot);
    engine.peers.get_mut(&loading).unwrap().ready_for_updates = false;
    for peer in engine.peers.values_mut() {
        peer.pending_shared.clear();
    }
    board(&mut engine, 5, 0, 1000);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    let told = |id: &str| -> Vec<Terminal> {
        engine.peers[id]
            .pending_shared
            .iter()
            .filter_map(|wire| decode(wire, engine.wire_profile))
            .collect()
    };
    let order = told(&ready);
    let (left, seated) = left_then_seated(&order, bot, PLAYER, 0);
    assert!(left < seated, "{order:?}");
    // One that is loading is told of the gun alone; it meets the bot later.
    let order = told(&loading);
    let (left, seated) = left_then_seated(&order, u16::MAX, PLAYER, 0);
    assert!(left < seated, "{order:?}");
    for id in [&ready, &loading] {
        assert_eq!(told(id).last().unwrap().bunker, Some((5, PLAYER, PLAYER)));
    }
}
