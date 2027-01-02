//! SYNTHETIC gunners who walk to their guns and make room for players. Without
//! a navmesh nothing sends a bot to a gun: tests of what happens there give a
//! bot the post themselves (`man`).
use super::*;
use crate::spawn_progression::tests::to_deploy_screen;
use crate::{
    bot_seats::tests::{
        at, clear_queue, crewmate, fixture, left_beside_the_wall, life as bot_life, position,
        records, stand, take_the_exits, turret, world,
    },
    seated_death::tests::{Terminal, decode},
    spawn_progression::dispatch,
    structures::domination_bunker_seat_tests::{
        destroy_hospital as destroy, empty_health, fixture_for_mode, place_exit, place_exits,
        place_hospital, rebuild_hospital,
    },
};

#[path = "bot_crew_starts_tests.rs"]
mod starts;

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
    engine.build_posts();
    // Nobody is to be sent to the other gun, or to be missed there.
    engine.bot_crews.posts.retain(|post| post.seat == GUN);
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

/// What the bot of hospital 5's gun does.
pub(crate) fn duty(engine: &World) -> Duty {
    post(engine, 5).duty
}

pub(crate) fn has_posts(engine: &World) -> bool {
    !engine.bot_crews.posts.is_empty()
}

/// The post at the gun of hospital `index`.
fn post(engine: &World, index: u16) -> &Post {
    let mut own = engine.bot_crews.posts.iter().filter(|post| {
        let gun = SeatIdentity::Bunker {
            index: Some(index),
            seat: 0,
        };
        post.seat == gun
    });
    let found = own.next().expect("a post");
    assert!(own.next().is_none(), "one post for hospital {index}");
    found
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
            |engine, _| walk(engine, 3.1),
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
        let seat = match who {
            // There is nothing to man there.
            "at a wrecked turret" | "at a destroyed bunker" => None,
            _ if yields => Some(1),
            _ => Some(0),
        };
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
    keeps_off(&mut engine, bot, None, 1050, 11_000);
    // Its time to come back is over: the post is no longer its own.
    tick(&mut engine, 11_000);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, bot, "left_bunker".into())]
    );
    keeps_off(&mut engine, bot, None, 11_050, 30_000);
    // It is at work, and the post has no bot, also once a seat is free.
    assert!(matches!(duty(&engine), Duty::Open { .. }));
    leave(&mut engine, 30_000);
    keeps_off(&mut engine, bot, None, 30_050, 40_000);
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

/// The active player, on foot `beside` metres from the mount point of hospital
/// 5, which is `above` metres over its feet, asks for `seat`.
fn ask_from(engine: &mut World, [beside, above]: [f32; 2], seat: u32) -> Option<(u16, u8)> {
    let [x, y, z] = MOUNT;
    engine.active.as_mut().unwrap().tracking.server_position(
        position([x, y - above, z + beside]),
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
    ask(engine, 5, seat, 1000);
    player_seat(engine)
}

#[test]
fn a_bot_at_the_gun_does_not_shorten_the_reach_of_players() {
    let places = [
        // Farther than a bot boards from: past the radius of 2 m, or higher.
        ([2.3, 0.], true),
        ([2.3, 1.5], true),
        ([2.95, 1.5], true),
        ([1., 2.65], true),
        ([1.9, -0.5], true),
        ([3.05, 1.5], false),
        ([1., 2.75], false),
        ([2.3, -0.5], false),
    ];
    for (place, boards) in places {
        let seated = |seat| boards.then_some((5, seat));
        // The gun is free.
        let (mut engine, bot) = manned(2);
        engine.unseat_bot(bot, "test", at(950), 1).unwrap();
        assert_eq!(ask_from(&mut engine, place, 0), seated(0), "{place:?}");
        // A bot is at it.
        let (mut engine, bot) = manned(2);
        assert_eq!(ask_from(&mut engine, place, 0), seated(0), "{place:?}");
        let stays = if boards { 1 } else { 0 };
        assert_eq!(bot_seat(&engine, bot), Some(stays), "{place:?}");
        // The bunker is full, and only bots can go: a passenger, or the gunner.
        for (players, passenger, seat) in [(10, true, 11), (11, false, 12), (11, false, 0)] {
            let (mut engine, ..) = full(players, passenger);
            let got = ask_from(&mut engine, place, seat);
            assert_eq!(got, seated(seat as u8), "{place:?} seat {seat}");
        }
    }
}

#[test]
fn a_bot_boards_only_with_its_body_at_the_mount_point() {
    let (engine, _) = manned(2);
    let hospital = engine.bunker_world.as_ref().unwrap().hospital(5).unwrap();
    let [x, y, z] = MOUNT;
    let far = position([0., 0., 0.]);
    let from = |[beside, above]: [f32; 2]| {
        can_board_from(&hospital, position([x, y - above, z + beside]), far)
    };
    assert!(from([1.95, 0.]) && from([1.95, 1.8]) && from([0.5, 1.95]) && from([1.7, -1.]));
    // From all of these a player may.
    assert!(!from([2.05, 0.]) && !from([2.3, 1.5]) && !from([1., 2.05]) && !from([1., 2.65]));
}

/// The exits are all taken, and some of the free ground around them is behind a
/// wall: a gunner leaves on the bunker's side of it, whatever sends it away.
#[test]
fn a_bot_that_gives_up_the_gun_does_not_end_up_behind_a_wall() {
    type Leave = fn(&mut World, u16);
    let ways: [(&str, Leave); 4] = [
        ("player_took_gun", |engine, _| {
            board(engine, 5, 0, 1000);
            tick(engine, 1050);
        }),
        ("player_took_seat", |engine, _| {
            // Eleven players: no seat is left for the bot.
            for seat in 1..=11 {
                let id = join(engine, OTHERS + seat);
                let actor = engine.peers.get_mut(&id).unwrap();
                (actor.mounted_bunker, actor.mounted_seat) = (Some(5), Some(seat as u8));
            }
            board(engine, 5, 12, 1000);
        }),
        ("squad_order", |engine, bot| {
            let ordered = squad(engine, bot);
            order(engine, ordered);
            tick(engine, 1000);
        }),
        ("dev_placement", |engine, bot| {
            engine
                .unseat_bot(bot, "dev_placement", at(1000), 1)
                .unwrap();
        }),
    ];
    for (reason, leave) in ways {
        let (mut engine, bot) = manned(2);
        take_the_exits(&mut engine);
        leave(&mut engine, bot);
        assert!(engine.bot_registry.bots[&bot].health > 0, "{reason}");
        let row = records(&engine, "bot_seat").pop().unwrap();
        assert_eq!(row["reason"], reason);
        left_beside_the_wall(&engine, bot);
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
            |engine| walk(engine, 3.1),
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
    walk(&mut engine, 3.1);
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
        assert_eq!(post(&engine, 5).last_player, None);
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
    let losses: [(&str, Loss); 3] = [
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
    ];
    for (why, lose) in losses {
        let (mut engine, bot) = manned(2);
        lose(&mut engine, bot);
        tick(&mut engine, 2050);
        assert_eq!(open_from(&engine), at(12_050), "{why}");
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
    to_deploy_screen(engine.active.as_mut().unwrap());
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

    // It takes no room in the queue: a player whose queue is just full gets it.
    let (mut engine, _, mate) = full(10, true);
    engine
        .unseat_bot(mate.unwrap(), "test", at(990), 1)
        .unwrap();
    let actor = engine.active.as_mut().unwrap();
    while actor.ordinary_shared_len() < actor.shared_queue_limit {
        actor.queue_shared(vec![0]);
    }
    due(&mut engine, 1000);
    assert_eq!(player_seat(&engine), Some((5, 12)));
    let actor = engine.active.as_ref().unwrap();
    assert!(!actor.replication_backlogged);
    assert!(
        actor
            .pending_shared
            .contains(actor.spawn_delta.as_ref().unwrap())
    );

    // Without crews it waits as well, as other players leave seats too, and so
    // it does in a world for one player: whatever waits there comes first.
    for (players, crews) in [(2, false), (1, false), (1, true)] {
        let (mut engine, _) = fixture(2);
        engine.maximum_players = players;
        if !crews {
            engine.v212 = None;
        }
        let actor = engine.active.as_mut().unwrap();
        actor.queue_shared(vec![0]);
        let replies = due(&mut engine, 1000);
        assert_eq!(player_seat(&engine), Some((5, 12)));
        let actor = engine.active.as_ref().unwrap();
        let spawn = actor.spawn_delta.as_ref().unwrap();
        let hex = protocol::encode_hex(spawn);
        let at_once = replies.iter().any(|reply| reply.payload_hex == hex);
        let case = (players, crews);
        assert!(actor.pending_shared.contains(spawn) && !at_once, "{case:?}");
    }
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
    to_deploy_screen(engine.peers.get_mut(&loading).unwrap());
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

// ---- Going to a gun ------------------------------------------------------

/// The first of [`staffed`]'s bots.
const FIRST: u16 = 20;
/// [`staffed`]'s objective.
const LANE: u16 = 10;
/// Where bots of the bunkers' side stand: three squads, all over the floor.
pub(crate) const DEFENDERS: [(u16, f32, f32); 6] = [
    (16, 8., 20.),
    (16, 8., 24.),
    (17, 30., 30.),
    (17, 30., 34.),
    (18, 10., 40.),
    (18, 10., 44.),
];
const ATTACKERS: [(u16, f32, f32); 2] = [(0, 55., 55.), (0, 55., 50.)];

/// Hospitals 5 at (20, 20) and 6 at (40, 40), whose exits are 2 m along +x and
/// whose mount points are 1.5 m up, on a floor bots can walk. `bots` stand on
/// it as (squad, x, z), numbered from [`FIRST`]. Every squad's objective is at
/// (50, 10). The player is on foot, far from both.
pub(crate) fn staffed(game_type: u8, bots: &[(u16, f32, f32)]) -> World {
    staffed_on(game_type, bots, &[[1., 1., 59., 59.]])
}

/// [`staffed`], with bots walking only on `patches`: (min x, min z, max x,
/// max z).
fn staffed_on(game_type: u8, bots: &[(u16, f32, f32)], patches: &[[f32; 4]]) -> World {
    let (mut engine, donor) = fixture(game_type);
    for (hospital, x) in [(5, 20.), (6, 40.)] {
        place_hospital(&mut engine, hospital, [x, 1.5, x]);
        place_exit(&mut engine, hospital, [x, 0., x]);
    }
    let map = engine.map_name().to_owned();
    let mesh = floor_mesh(engine.collision_world.as_ref().unwrap(), &map, patches);
    let mut engine = engine.with_navmesh_world(mesh);
    let donor = engine.bot_registry.bots.remove(&donor).unwrap();
    engine.bot_registry.bots.clear();
    for (slot, &(squad, x, z)) in bots.iter().enumerate() {
        let index = FIRST + slot as u16;
        let mut bot = donor.clone();
        bot.target.object_index = index;
        bot.target.squad = replication::SquadAddress::from_index(squad).unwrap();
        bot.slot = slot;
        assert!(engine.bot_registry.bots.insert(index, bot).is_none());
        // At the height the terrain holds a body, so it can walk at once.
        stand(&mut engine, index, [x, 0.005, z]);
    }
    // No more places than bots, so none joins them.
    bot_registry::identity_tests::adopt_population(&mut engine, 16);
    let slots: Vec<_> = bots
        .iter()
        .map(|&(squad, x, z)| {
            json!({"team":squad / 16,"squad":squad,"position":{"x":x,"y":0.,"z":z}})
        })
        .collect();
    let mut config: bot_registry::BotPopulation = serde_json::from_value(json!({
        "format":"mag_bot_population_v1","map_name":map,"autonomous":true,
        "firearms":{"enabled":false},"slots":slots}))
    .unwrap();
    let mut policy = bot_objectives::ObjectivePolicy::bundled();
    // What bots do must not depend on how fast this machine is.
    policy.planning_slice_us = u64::MAX;
    policy.wave_planning_slice_us = u64::MAX;
    config.objective_policy = Some(policy);
    engine.bot_registry.config = Some(config);
    let catalog = objectives(&map, game_type);
    engine.objective_world = Some(objective_control::ObjectiveWorld::new(&catalog));
    engine.objective_catalog = Some(catalog);
    walk_to(&mut engine, [55., 0., 5.]);
    clear_queue(&mut engine);
    engine
}

fn objectives(map: &str, game_type: u8) -> objective_catalog::ObjectiveCatalog {
    let squads: Vec<_> = (0..32)
        .map(|squad| {
            json!({"team":squad / 16,"squad_index":squad,"initial_objective_index":LANE,
                "authored_objectives":[{"object_index":LANE,"order":1}]})
        })
        .collect();
    serde_json::from_value(
        json!({"schema_version":1,"format":"mag_retail_objective_catalog",
        "application_id":20231,"protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,
        "game_type":game_type,"map_name":map,"entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":"0".repeat(64),
            "binding_capture_sha256":"1".repeat(64),"startup_proof_sha256":"2".repeat(64),
            "source_image_sha256":"3".repeat(64),
            "capture_qualification":"bounded_concurrent_token_slot_capture"},
        "objects":[{"token":"0x0000000a","object_index":LANE,"initial_state":1,
            "interaction":{"owner_team":1,"activate_ms":100,"complete_ms":20_000,
                "deactivate_ms":100,"can_deactivate":true,"position":[50.,0.,10.],
                "trigger_count":1,"maximum_distance_m":3.,
                "distance_policy":"development_point_distance"}}],
        "squads":squads}),
    )
    .unwrap()
}

/// A navmesh of the flat `patches` alone.
fn floor_mesh(
    world: &collision::CollisionWorld,
    map: &str,
    patches: &[[f32; 4]],
) -> navmesh::NavMesh {
    use sha2::{Digest, Sha256};
    let vertices: Vec<[f32; 3]> = patches
        .iter()
        .flat_map(|&[min_x, min_z, max_x, max_z]| {
            [
                [min_x, 0., min_z],
                [max_x, 0., min_z],
                [max_x, 0., max_z],
                [min_x, 0., max_z],
            ]
        })
        .collect();
    let triangles: Vec<_> = (0..vertices.len() as u32)
        .step_by(4)
        .flat_map(|i| [[i, i + 2, i + 1], [i, i + 3, i + 2]])
        .collect();
    let mut hash = Sha256::new();
    hash.update(b"MAG-NAV-GEOMETRY-v1\0");
    hash.update((vertices.len() as u32).to_le_bytes());
    hash.update((triangles.len() as u32).to_le_bytes());
    for x in vertices.iter().flatten() {
        hash.update(x.to_le_bytes());
    }
    for index in triangles.iter().flatten() {
        hash.update(index.to_le_bytes());
    }
    let artifact = navmesh::bake(navmesh::BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: map.into(),
        world_sha256: world.source_sha256().into(),
        geometry_sha256: format!("{:x}", hash.finalize()),
        bounds: navmesh::Bounds {
            min: [-1., -1., -1.],
            max: [61., 4., 61.],
        },
        physics_regions: world.metadata().physics_regions.clone(),
        vertices,
        triangles,
    })
    .unwrap();
    navmesh::NavMesh::load(artifact, world.source_sha256(), map).unwrap()
}

/// Put the active player on foot at `to`.
fn walk_to(engine: &mut World, to: [f32; 3]) {
    let [x, y, z] = MOUNT;
    walk(engine, 0.);
    let actor = engine.active.as_mut().unwrap();
    assert_eq!(
        actor.tracking.sample.unwrap().position,
        position([x, y, z]),
        "on foot"
    );
    actor.tracking.server_position(
        position(to),
        player_tracking::PositionOrigin::ServerSpawn,
        1,
    );
}

/// Everything bots do in a world tick, every 50 ms from `from` to `to`, until
/// `done`. Returns when it was.
fn run(engine: &mut World, from: u64, to: u64, done: impl Fn(&World) -> bool) -> Option<u64> {
    for ms in (from..=to).step_by(50) {
        // A player that keeps sending is not idle.
        engine.active.as_mut().unwrap().last_event = at(ms);
        engine.tick_bot_crews(at(ms), 1).unwrap();
        engine.tick_bot_perception(at(ms), 1).unwrap();
        engine.tick_bot_cover(at(ms), 1).unwrap();
        engine.tick_bots(at(ms), 1).unwrap();
        engine.tick_bot_firearms(at(ms), 1).unwrap();
        // The client takes what it is sent.
        engine.active.as_mut().unwrap().pending_shared.clear();
        if done(engine) {
            return Some(ms);
        }
    }
    None
}

/// The bot walking to the gun of hospital `index`.
pub(crate) fn walker(engine: &World, index: u16) -> Option<u16> {
    match post(engine, index).duty {
        Duty::Walking { crew, .. } => {
            assert_eq!(crew.generation, bot_life(engine, crew.bot));
            assert!(engine.bot_registry.bots[&crew.bot].crew_walk);
            Some(crew.bot)
        }
        _ => None,
    }
}

/// The bot at the gun of hospital `index`.
pub(crate) fn gunner(engine: &World, index: u16) -> Option<u16> {
    let Duty::Manned(crew) = post(engine, index).duty else {
        return None;
    };
    let gun = SeatIdentity::Bunker {
        index: Some(index),
        seat: 0,
    };
    let held = engine.bot_registry.bots[&crew.bot].seat;
    (held.is_some_and(|held| held.seat == gun)
        && turret(engine, index).bot_grant(crew.bot, crew.generation))
    .then_some(crew.bot)
}

fn squad(engine: &World, bot: u16) -> u16 {
    engine.bot_registry.bots[&bot].target.squad.squad_index()
}

/// The bots of the crew records `op`, with their reasons.
pub(crate) fn crew_rows(engine: &World, op: &str) -> Vec<(u16, u16, String)> {
    records(engine, op)
        .iter()
        .map(|row| {
            (
                row["bunker_index"].as_u64().unwrap() as u16,
                row["object_index"].as_u64().unwrap() as u16,
                row["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// Bot `bot` is on foot, alive and free for its other work.
fn at_work(engine: &World, bot: u16) -> bool {
    let bot = &engine.bot_registry.bots[&bot];
    bot.health > 0 && !bot.on_crew_duty()
}

#[test]
fn every_turret_gets_one_gunner_from_its_own_side() {
    for game_type in [2, 1] {
        let bots = [&DEFENDERS[..], &ATTACKERS].concat();
        let mut engine = staffed(game_type, &bots);
        let manned = |engine: &World| gunner(engine, 5).and(gunner(engine, 6)).is_some();
        let done = run(&mut engine, 1000, 20_000, manned);
        assert!(done.is_some(), "{:?}", engine.bot_crews.posts);
        let gunners = [5, 6].map(|index| gunner(&engine, index).unwrap());
        assert_ne!(squad(&engine, gunners[0]), squad(&engine, gunners[1]));
        assert!(gunners.iter().all(|&bot| squad(&engine, bot) >= 16));
        // Both were sent in the first tick, once each, and nobody else.
        let assigned = records(&engine, "bot_crew_assigned");
        assert_eq!(assigned.len(), 2);
        for (row, (index, bot)) in assigned.iter().zip([5, 6].into_iter().zip(gunners)) {
            assert_eq!(
                (&row["bunker_index"], &row["object_index"]),
                (&json!(index), &json!(bot))
            );
            assert_eq!(row["timestamp_ms"], 1000);
            assert_eq!(row["generation"], bot_life(&engine, bot));
            assert_eq!(row["squad_index"], squad(&engine, bot));
            assert!(row["route_m"].as_f64().unwrap() > 1., "{row}");
            assert_eq!(row["ended"], json!([]));
        }
        let seats: BTreeSet<_> = records(&engine, "bot_seat")
            .iter()
            .map(|row| {
                assert_eq!(
                    (&row["to_seat"], &row["from_seat"]),
                    (&json!(0), &json!(null))
                );
                assert_eq!(row["reason"], "sent_to_gun");
                (
                    row["bunker_index"].as_u64().unwrap() as u16,
                    row["object_index"].as_u64().unwrap() as u16,
                )
            })
            .collect();
        assert_eq!(seats, BTreeSet::from([(5, gunners[0]), (6, gunners[1])]));
        assert_eq!(crew_rows(&engine, "bot_crew_boarded").len(), 2);
        // They stay, and the rest go on with their work.
        assert_eq!(
            run(&mut engine, 20_050, 30_000, |engine| !manned(engine)),
            None
        );
        assert_eq!(records(&engine, "bot_crew_assigned").len(), 2);
        assert!(crew_rows(&engine, "bot_crew_released").is_empty());
        for (bot, held) in &engine.bot_registry.bots {
            assert_eq!(held.on_crew_duty(), gunners.contains(bot), "bot {bot}");
        }
    }
}

#[test]
fn a_squad_gives_two_gunners_only_when_no_other_squad_can() {
    // Squad 16 has the two best bots; 17 is farther from both guns.
    let near = [(16, 19., 22.), (16, 39., 42.), (17, 5., 55.)];
    let mut engine = staffed(2, &near);
    tick(&mut engine, 1000);
    let sent = [5, 6].map(|index| walker(&engine, index).unwrap());
    assert_eq!(sent.map(|bot| squad(&engine, bot)), [16, 17]);
    let mut engine = staffed(2, &near[..2]);
    tick(&mut engine, 1000);
    assert_eq!(
        [5, 6].map(|index| walker(&engine, index).unwrap()),
        [20, 21]
    );
}

/// The bot chosen for hospital 5 among `bots`, after `change`.
fn chosen(bots: &[(u16, f32, f32)], change: impl FnOnce(&mut World)) -> Option<u16> {
    let mut engine = staffed(2, bots);
    change(&mut engine);
    tick(&mut engine, 1000);
    walker(&engine, 5)
}

#[test]
fn the_bot_that_spawned_there_goes_first_then_one_without_a_medkit_then_the_nearest() {
    let bots = [(16, 18., 24.), (16, 18., 30.), (16, 18., 45.)];
    let set = |engine: &mut World, bot: u16, spawn: Option<u16>| {
        engine.bot_registry.bots.get_mut(&bot).unwrap().life_spawn = spawn;
    };
    assert_eq!(chosen(&bots, |_| {}), Some(20));
    // Hospital 5 is spawn point 1, and hospital 6 is point 2.
    assert_eq!(chosen(&bots, |engine| set(engine, 22, Some(1))), Some(22));
    assert_eq!(chosen(&bots, |engine| set(engine, 22, Some(2))), Some(20));
    let medics = |engine: &mut World, who: &[u16]| {
        let items = bot_registry::identity_tests::bootstrap_items()
            .with_retail_combat(bot_teammate_healing_tests::medic_combat());
        engine.item_catalog = std::sync::Arc::new(items);
        for bot in who {
            let bot = engine.bot_registry.bots.get_mut(bot).unwrap();
            let kit = bot.target.loadout.clone();
            bot.target.loadout =
                bot_teammate_healing_tests::with_item(kit, bot_teammate_healing_tests::MEDKIT);
        }
    };
    assert_eq!(chosen(&bots, |engine| medics(engine, &[20])), Some(21));
    assert_eq!(
        chosen(&bots, |engine| medics(engine, &[20, 21, 22])),
        Some(20)
    );
    let spawned_medic = |engine: &mut World| {
        medics(engine, &[22]);
        set(engine, 22, Some(1));
    };
    assert_eq!(chosen(&bots, spawned_medic), Some(22));
}

#[test]
fn only_a_free_bot_of_the_bunkers_side_is_chosen() {
    type Change = fn(&mut World, &mut bot_registry::WorldBot);
    let cases: [(&str, Change); 13] = [
        ("dead", |_, bot| bot.health = 0),
        ("in the air", |_, bot| {
            let runtime = bot.target.runtime.as_mut().unwrap();
            runtime.physics_motion.as_mut().unwrap().grounded = false;
        }),
        ("on another body", |_, bot| {
            let runtime = bot.target.runtime.as_mut().unwrap();
            runtime.navmesh_state.on_player = true;
        }),
        ("held", |_, bot| bot.dev_held = true),
        ("seated", |_, bot| {
            bot.seat = Some(character_seats::BotSeat::at(
                SeatIdentity::Bunker {
                    index: Some(6),
                    seat: 3,
                },
                Duration::ZERO,
            ));
        }),
        ("an operator", |_, bot| bot.task.operator = true),
        ("in a passage", |_, bot| bot.drop_waiting = Some(1)),
        ("repairing", |_, bot| bot.task.repair = Some(LANE)),
        ("at an armed objective", |_, bot| {
            bot.task.armed = Some(bot_armed_objectives::Assignment {
                objective: LANE,
                duty: bot_armed_objectives::Duty::Converge,
                slot: 0,
            });
        }),
        ("a medic on its way", |_, bot| {
            bot.medic_approach = Some(bot_medic_approach::Approach {
                patient: bot_medic_approach::Patient::Human(PLAYER),
                generation: 1,
                since: at(0),
                best_distance_m: 5.,
                progress_at: at(1000),
                arrived: false,
                deadline: at(30_000),
            });
        }),
        ("in a squad with an order", |engine, bot| {
            let orders = &mut engine.bot_registry.director.squad_orders;
            orders.ordered.insert(bot.target.squad.squad_index());
        }),
        ("on the other side", |_, bot| {
            bot.target.squad = replication::SquadAddress::from_index(1).unwrap();
        }),
        ("of another faction", |_, bot| bot.target.faction += 1),
    ];
    for (what, change) in cases {
        let mut engine = staffed(2, &[(16, 18., 24.), (17, 18., 50.)]);
        let mut bot = engine.bot_registry.bots.remove(&FIRST).unwrap();
        change(&mut engine, &mut bot);
        engine.bot_registry.bots.insert(FIRST, bot);
        destroy(&mut engine, 6);
        tick(&mut engine, 1000);
        assert_eq!(walker(&engine, 5), Some(FIRST + 1), "{what}");
    }
}

#[test]
fn the_gunner_walks_to_the_exit_and_boards_there_when_the_mount_point_is_out_of_reach() {
    // Coming from -x it passes under the mount point on its way to the exit.
    for (mount_y, boards_at) in [(1.5, 18.0..18.6), (2.4, 20.4..22.1)] {
        let mut engine = staffed(2, &[(16, 5., 20.)]);
        place_hospital(&mut engine, 5, [20., mount_y, 20.]);
        place_exit(&mut engine, 5, [20., 0., 20.]);
        destroy(&mut engine, 6);
        tick(&mut engine, 1000);
        let Duty::Walking { goal, .. } = duty(&engine) else {
            panic!("{:?}", duty(&engine))
        };
        assert_eq!(goal, position([22., 0., 20.]));
        let mut last = position([0.; 3]);
        for ms in (1050..20_000).step_by(50) {
            let target = &engine.bot_registry.bots[&FIRST].target;
            last = target.runtime.unwrap().position;
            if run(&mut engine, ms, ms, |engine| gunner(engine, 5).is_some()).is_some() {
                break;
            }
        }
        assert_eq!(gunner(&engine, 5), Some(FIRST), "{mount_y} m");
        assert!(boards_at.contains(&last.x), "{mount_y} m: {last:?}");
        assert!((last.z - 20.).abs() < 0.5);
    }
}

/// The log `writer` holds, without how long the server took for things.
fn untimed(writer: &[u8]) -> String {
    fn strip(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                // The waiting record derives this flag from planning_query_us > 0.
                if fields.contains_key("planning_query_us") {
                    fields.remove("planning_query");
                }
                fields.retain(|name, _| !name.ends_with("_us"));
                fields.values_mut().for_each(strip);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut log = String::new();
    for line in std::str::from_utf8(writer).unwrap().lines() {
        let mut row = serde_json::from_str(line).unwrap();
        strip(&mut row);
        log += &format!("{row}\n");
    }
    log
}

#[test]
fn with_the_switch_off_no_post_exists_and_no_record_is_written() {
    let log = |crews: Option<Option<&str>>| {
        let mut engine = staffed(2, &[&DEFENDERS[..], &ATTACKERS].concat());
        let config = protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret"), None, None)
            .unwrap();
        let config = match crews {
            Some(value) => config.with_bot_crews(value).unwrap(),
            None => config,
        };
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            config,
        ));
        run(&mut engine, 1000, 11_000, |_| false);
        (untimed(&engine.writer), engine)
    };
    let (absent, _) = log(None);
    assert!(!absent.is_empty());
    for value in [None, Some("")] {
        let (off, engine) = log(Some(value));
        assert_eq!(off, absent);
        assert_eq!(engine.bot_crews, Crews::default());
        assert!(
            engine
                .bot_registry
                .bots
                .values()
                .all(|bot| !bot.on_crew_duty())
        );
        assert!(!off.contains("bot_crew") && !off.contains("bot_seat"));
    }
    // The setting is all that kept them away.
    let (on, _) = log(Some(Some("turrets")));
    assert!(on.contains("bot_crew_boarded"));
}

#[test]
fn guns_wait_for_the_match_and_only_two_modes_have_posts() {
    let mut engine = staffed(2, &DEFENDERS);
    engine.match_started = false;
    tick(&mut engine, 1000);
    assert_eq!(engine.bot_crews, Crews::default());
    engine.match_started = true;
    tick(&mut engine, 1050);
    assert!(walker(&engine, 5).and(walker(&engine, 6)).is_some());

    let mut engine = staffed(2, &DEFENDERS);
    engine
        .spawn_catalog
        .as_mut()
        .unwrap()
        .set_game_type_for_test(0);
    tick(&mut engine, 1000);
    assert_eq!(engine.bot_crews, Crews::default());
}

#[test]
fn a_bunker_the_clients_are_not_sent_has_no_post() {
    // Dev test aid: only hospital 5 goes to the clients.
    let mut engine = staffed(2, &DEFENDERS);
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret"), None, None)
            .unwrap()
            .with_bot_crews(Some("turrets"))
            .unwrap()
            .with_emplacement_only(Some("5:2"))
            .unwrap(),
    ));
    tick(&mut engine, 1000);
    let [only] = &engine.bot_crews.posts[..] else {
        panic!("{:?}", engine.bot_crews.posts)
    };
    assert_eq!(only.seat, GUN);
}

/// Squad `squad` starts following its player leader's order.
fn order(engine: &mut World, squad: u16) {
    engine
        .bot_registry
        .director
        .squad_orders
        .ordered
        .insert(squad);
}

#[test]
fn a_leaders_order_takes_the_gunner_and_the_post_picks_another_squad() {
    // On its way.
    let mut engine = staffed(2, &DEFENDERS);
    destroy(&mut engine, 6);
    tick(&mut engine, 1000);
    let first = walker(&engine, 5).unwrap();
    let ordered = squad(&engine, first);
    order(&mut engine, ordered);
    tick(&mut engine, 1050);
    assert!(at_work(&engine, first));
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, first, "squad_order".into())]
    );
    tick(&mut engine, 1300);
    let next = walker(&engine, 5).unwrap();
    assert_ne!(squad(&engine, next), ordered);

    // At the gun, and in the passenger seat it yielded to.
    for yields in [false, true] {
        let mut engine = staffed(2, &DEFENDERS);
        destroy(&mut engine, 6);
        let done = run(&mut engine, 1000, 15_000, |engine| {
            gunner(engine, 5).is_some()
        })
        .unwrap();
        let first = gunner(&engine, 5).unwrap();
        let mut now = done + 50;
        if yields {
            walk(&mut engine, 4.);
            tick(&mut engine, now);
            assert_eq!(bot_seat(&engine, first), Some(1));
            walk_to(&mut engine, [55., 0., 5.]);
            now += 50;
        }
        let ordered = squad(&engine, first);
        order(&mut engine, ordered);
        tick(&mut engine, now);
        assert_eq!(bot_seat(&engine, first), None);
        assert!(at_work(&engine, first) && !turret(&engine, 5).has_grant());
        let left = records(&engine, "bot_seat").pop().unwrap();
        assert_eq!(
            (&left["to_seat"], &left["reason"]),
            (&json!(null), &json!("squad_order"))
        );
        assert_eq!(
            crew_rows(&engine, "bot_crew_released"),
            [(5, first, "squad_order".into())]
        );
        // An emptied post is filled again after 10 seconds, not before.
        tick(&mut engine, now + 9_950);
        assert_eq!(open_from(&engine), at(now + 10_000));
        tick(&mut engine, now + 10_250);
        let next = walker(&engine, 5).unwrap();
        assert_ne!(squad(&engine, next), ordered);
    }
}

#[test]
fn a_bot_on_crew_duty_gets_no_other_work() {
    let put = |engine: &mut World, bot: u16, on_duty: bool| {
        engine.bot_registry.bots.get_mut(&bot).unwrap().crew_walk = on_duty;
    };
    for on_duty in [false, true] {
        // An armed charge, and then its disarming.
        let slots = [
            (1, 16, 64., 60.),
            (1, 17, 90., 60.),
            (0, 0, 20., 20.),
            (0, 1, 24., 20.),
        ];
        let mut engine = bot_armed_objectives::tests::engine(&slots, true);
        let nearest = bot_armed_objectives::tests::bot_at(&engine, 64., 60.);
        put(&mut engine, nearest, on_duty);
        engine
            .objective_world
            .as_mut()
            .unwrap()
            .development_arm(bot_armed_objectives::tests::PLANTED, at(150))
            .unwrap();
        for ms in [200, 250, 300] {
            bot_armed_objectives::tests::plan_tick(&mut engine, ms);
        }
        let task = &engine.bot_registry.bots[&nearest].task;
        assert_eq!(task.armed.is_none(), on_duty);
        assert_eq!(task.objective.is_none(), on_duty);
        assert_eq!(!task.operator, on_duty, "operator");
        // It does not count among those who defend the objective either.
        let has_duty = records(&engine, "bot_armed_objective_duty")
            .iter()
            .any(|row| row["object_index"] == nearest);
        assert_eq!(!has_duty, on_duty, "armed objective");

        // A downed teammate.
        let slots = [(1, 16, 50., 60.), (1, 16, 62., 60.), (0, 0, 100., 20.)];
        let mut engine = bot_medic_approach::tests::world(&slots, &[(50., 60.)]);
        let [medic, patient] =
            [50., 62.].map(|x| bot_armed_objectives::tests::bot_at(&engine, x, 60.));
        put(&mut engine, medic, on_duty);
        bot_medic_approach::tests::down(&mut engine, patient, at(0));
        bot_armed_objectives::tests::plan_tick(&mut engine, 1000);
        let sent = engine.bot_registry.bots[&medic].medic_approach.is_some();
        assert_eq!(!sent, on_duty, "medic");

        // A shot from a player it can take cover from.
        let (mut engine, bot) = bot_cover_tests::fixture("CREW", [34.5, 33.], false);
        engine.active.as_mut().unwrap().tracking.server_position(
            position([28., 0., 14.]),
            player_tracking::PositionOrigin::ServerSpawn,
            0,
        );
        put(&mut engine, bot, on_duty);
        bot_cover_tests::tick(&mut engine, 0);
        bot_cover_tests::hit_from(&mut engine, bot, 0);
        for ms in (50..2000).step_by(50) {
            bot_cover_tests::tick(&mut engine, ms);
        }
        assert_eq!(records(&engine, "bot_cover_start").is_empty(), on_duty);
    }
}

#[test]
fn a_walk_ends_the_bots_cover_in_its_own_record() {
    let (mut engine, bot) = bot_cover_tests::fixture("CREW", [34.5, 33.], false);
    engine.active.as_mut().unwrap().tracking.server_position(
        position([28., 0., 14.]),
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
    bot_cover_tests::tick(&mut engine, 0);
    bot_cover_tests::hit_from(&mut engine, bot, 0);
    for ms in (50..2000).step_by(50) {
        bot_cover_tests::tick(&mut engine, ms);
    }
    assert!(engine.bot_cover.episode(bot).is_some());
    // The same bot, in a world with an open gun.
    let mut world = staffed(2, &[]);
    let hospital = world.bunker_world.as_ref().unwrap().hospital(5).unwrap();
    let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
    held.target.faction = hospital.faction;
    held.target.squad = replication::SquadAddress::from_index(16).unwrap();
    engine.bunker_world = world.bunker_world.take();
    engine.v212 = world.v212;
    let mesh = engine.navmesh_world.clone().unwrap();
    let open = Duty::Open { retry_at: at(0) };
    let mut post = Post::new(GUN, open);
    let choice = Choice {
        slot: 0,
        crew: Crew {
            bot,
            generation: bot_life(&engine, bot),
        },
        squad: 16,
        no_route: None,
        from_elsewhere: true,
        medic: false,
        goal: position([22., 0., 20.]),
        distance_m: 1.,
    };
    let sent = engine.send_gunner(&mut post, &choice, &mesh, at(2000), 1);
    assert_eq!(sent, Ok(true), "{:?}", engine.bot_crews.unroutable);
    assert!(engine.bot_cover.episode(bot).is_none());
    let row = records(&engine, "bot_crew_assigned").pop().unwrap();
    assert_eq!(row["ended"][0]["op"], "bot_cover_end");
    assert!(records(&engine, "bot_cover_end").is_empty());
}

#[test]
fn a_stuck_walk_is_given_up_and_an_unreachable_post_rests() {
    // Nothing moves the bots here but the posts: every walk is stuck.
    let bots = [
        (16, 18., 30.),
        (17, 18., 32.),
        (18, 18., 34.),
        (19, 18., 36.),
    ];
    let mut engine = staffed(2, &bots);
    destroy(&mut engine, 6);
    let mut now = 1000;
    tick(&mut engine, now);
    for bot in [20, 21, 22] {
        assert_eq!(walker(&engine, 5), Some(bot));
        tick(&mut engine, now + 5950);
        assert_eq!(walker(&engine, 5), Some(bot));
        assert!(records(&engine, "bot_crew_unreachable").is_empty());
        tick(&mut engine, now + 6000);
        assert!(at_work(&engine, bot));
        // The next one goes at the next look for bots.
        now += 6250;
        tick(&mut engine, now);
    }
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [20, 21, 22].map(|bot| (5, bot, "no_progress".into()))
    );
    // Three different bots failed: a minute's rest, recorded once.
    now -= 250;
    let rest = records(&engine, "bot_crew_unreachable");
    let failures: Vec<_> = [20, 21, 22]
        .map(|bot| {
            json!({"object_index":bot,"generation":bot_life(&engine, bot),"reason":"no_progress"})
        })
        .into();
    assert_eq!(rest.len(), 1);
    assert_eq!(
        (
            &rest[0]["bunker_index"],
            &rest[0]["rest_ms"],
            &rest[0]["failures"]
        ),
        (&json!(5), &json!(60_000), &json!(failures))
    );
    let written = engine.writer.len();
    for ms in (now + 50..now + 60_000).step_by(250) {
        tick(&mut engine, ms);
        assert_eq!(open_from(&engine), at(now + 60_000));
    }
    assert_eq!(engine.writer.len(), written);
    // Then a bot that has not failed is sent.
    now += 60_250;
    tick(&mut engine, now);
    assert_eq!(walker(&engine, 5), Some(23));
    // With nobody left to try, the post just waits. A new life may try again.
    tick(&mut engine, now + 6000);
    let written = engine.writer.len();
    for ms in (now + 6050..now + 10_000).step_by(50) {
        tick(&mut engine, ms);
    }
    assert_eq!((walker(&engine, 5), engine.writer.len()), (None, written));
    let bot = engine.bot_registry.bots.get_mut(&21).unwrap();
    bot.target.runtime.as_mut().unwrap().generation += 1;
    tick(&mut engine, now + 10_250);
    assert_eq!(walker(&engine, 5), Some(21));
}

#[test]
fn getting_nearer_or_fighting_is_not_being_stuck() {
    let mut engine = staffed(2, &[(16, 18., 50.)]);
    destroy(&mut engine, 6);
    tick(&mut engine, 1000);
    // A little nearer every 5 seconds, then held up by a threat.
    let mut now = 1000;
    for step in 1..5 {
        now += 5000;
        stand_walker(&mut engine, FIRST, [18., 0.005, 50. - step as f32]);
        tick(&mut engine, now);
        assert_eq!(walker(&engine, 5), Some(FIRST), "step {step}");
    }
    engine.bot_perception.hold_for_test(FIRST, at(now));
    for _ in 0..4 {
        now += 5000;
        tick(&mut engine, now);
        assert_eq!(walker(&engine, 5), Some(FIRST));
    }
    engine.bot_perception = Default::default();
    tick(&mut engine, now + 6000);
    assert_eq!(walker(&engine, 5), None);
}

/// Move a walking bot along without ending its walk.
fn stand_walker(engine: &mut World, bot: u16, to: [f32; 3]) {
    let target = &mut engine.bot_registry.bots.get_mut(&bot).unwrap().target;
    target.position = position(to);
    let runtime = target.runtime.as_mut().unwrap();
    runtime.position = position(to);
    // Past the route's first point, where it began.
    runtime.navigation_waypoint = 1;
    runtime.physics_motion.as_mut().unwrap().position = to.map(f64::from);
}

/// Hospital 5 on an island of its own.
const ISLAND: &[[f32; 4]] = &[[1., 40., 59., 59.], [15., 15., 30., 30.]];
/// Hospital 5 behind three long corridors.
const MAZE: &[[f32; 4]] = &[
    [1., 48., 59., 52.],
    [55., 38., 59., 52.],
    [1., 38., 59., 42.],
    [1., 28., 5., 42.],
    [1., 28., 59., 32.],
    [55., 18., 59., 32.],
    [15., 18., 59., 22.],
];

#[test]
fn a_way_that_is_too_long_is_no_failure_and_is_planned_again_when_it_can_be_short_enough() {
    let bots = [(16, 5., 50.), (17, 6., 50.), (18, 7., 50.), (19, 8., 50.)];
    let mut engine = staffed_on(2, &bots, MAZE);
    destroy(&mut engine, 6);
    ticks(&mut engine, 1000, 3000);
    // One is where the way is short, but nobody looks before it can have
    // walked there. Two are planned in a tick, the nearest first.
    let mesh = engine.navmesh_world.clone().unwrap();
    let way = mesh.route([5., 0.005, 50.], [22., 0., 20.], 5.).unwrap();
    assert!(
        way.length_m > 192.,
        "longer than a route may be: {}",
        way.length_m
    );
    let walk_ms = ((way.length_m - 120.) / 4.5 * 1000.) as u64;
    put(&mut engine, 20, [20., 0.005, 30.]);
    let mut now = 3000;
    while walker(&engine, 5).is_none() && now < 60_000 {
        tick(&mut engine, now);
        now += 50;
    }
    assert_eq!(walker(&engine, 5), Some(20));
    assert!(
        (1000 + walk_ms..1500 + walk_ms).contains(&now),
        "{now} {walk_ms}"
    );
    let post_5 = post(&engine, 5);
    assert!(post_5.failures.is_empty() && post_5.unfit.is_empty());
    // With nobody nearer the gun stays open, and says why once.
    let mut engine = staffed_on(2, &bots, MAZE);
    destroy(&mut engine, 6);
    for ms in (1000..100_000).step_by(50) {
        tick(&mut engine, ms);
        assert!(open_from(&engine) <= at(ms), "no rest");
    }
    let [(reason, when, 4, dropped)] = &empty(&engine)[..] else {
        panic!("{:?}", empty(&engine))
    };
    assert_eq!(reason, "route_too_long");
    assert_eq!(dropped, &json!({"route_too_long":4}));
    assert!((11_000..=11_250).contains(when), "{when}");
    assert!(records(&engine, "bot_crew_assigned").is_empty());
}

#[test]
fn no_bot_is_sent_or_boards_while_a_player_aboard_could_have_the_gun() {
    let mut engine = staffed(2, &DEFENDERS);
    destroy(&mut engine, 6);
    board(&mut engine, 5, 3, 900);
    for ms in (1000..60_000).step_by(250) {
        tick(&mut engine, ms);
        assert!(matches!(duty(&engine), Duty::Open { .. }));
    }
    assert!(records(&engine, "bot_crew_assigned").is_empty());
    leave(&mut engine, 60_010);
    walk_to(&mut engine, [55., 0., 5.]);
    tick(&mut engine, 60_050);
    let bot = walker(&engine, 5).unwrap();
    // One who boards while the bot is on its way sends it back to work.
    board(&mut engine, 5, 3, 60_100);
    tick(&mut engine, 60_150);
    assert!(at_work(&engine, bot));
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, bot, "player_aboard".into())]
    );
    for ms in (60_200..70_000).step_by(250) {
        tick(&mut engine, ms);
        assert!(matches!(duty(&engine), Duty::Open { .. }));
    }
    // So does one who takes the gun, and the post waits until they have left it.
    leave(&mut engine, 70_010);
    walk_to(&mut engine, [55., 0., 5.]);
    tick(&mut engine, 70_250);
    let bot = walker(&engine, 5).unwrap();
    board(&mut engine, 5, 0, 70_300);
    tick(&mut engine, 70_350);
    assert!(at_work(&engine, bot));
    let released = crew_rows(&engine, "bot_crew_released").pop().unwrap();
    assert_eq!(released, (5, bot, "player_took_gun".into()));
    assert!(open_from(&engine) > at(1_000_000));
    leave(&mut engine, 80_000);
    tick(&mut engine, 80_050);
    assert_eq!(open_from(&engine), at(90_050));
}

/// [`staffed`] with one bot standing at hospital 5's exit, on its way to the
/// gun since 1000 ms, while the player stands 4 m from the mount point.
fn waiting_at_the_exit() -> World {
    let mut engine = staffed(2, &[(16, 22., 20.), (17, 5., 50.)]);
    destroy(&mut engine, 6);
    walk(&mut engine, 4.);
    tick(&mut engine, 1000);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    tick(&mut engine, 1050);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    engine
}

#[test]
fn a_bot_at_the_bunker_leaves_the_gun_to_players_on_foot_for_ten_seconds() {
    let mut engine = waiting_at_the_exit();
    // They do not take it: then the bot does, and is not driven off again.
    for ms in (1100..11_050).step_by(50) {
        tick(&mut engine, ms);
        assert_eq!(walker(&engine, 5), Some(FIRST), "{ms}");
    }
    tick(&mut engine, 11_050);
    assert_eq!(gunner(&engine, 5), Some(FIRST));
    for ms in (11_100..30_000).step_by(250) {
        tick(&mut engine, ms);
        assert_eq!(gunner(&engine, 5), Some(FIRST));
    }
    // Once they have gone, it need not wait.
    let mut engine = waiting_at_the_exit();
    walk(&mut engine, 5.5);
    tick(&mut engine, 2000);
    assert_eq!(gunner(&engine, 5), Some(FIRST));
    // Someone else who comes later has what is left of that time. After it
    // the bot takes the gun and does not give way to them there either.
    let mut engine = waiting_at_the_exit();
    join(&mut engine, OTHERS);
    tick(&mut engine, 10_000);
    act_as(&mut engine, OTHERS);
    walk(&mut engine, 4.);
    act_as(&mut engine, PLAYER);
    tick(&mut engine, 10_050);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    tick(&mut engine, 11_050);
    assert_eq!(gunner(&engine, 5), Some(FIRST));
    // The gun is theirs whenever they ask.
    let mut engine = waiting_at_the_exit();
    board(&mut engine, 5, 0, 2000);
    assert_eq!(player_seat(&engine), Some((5, 0)));
    tick(&mut engine, 2050);
    assert!(at_work(&engine, FIRST));
    assert!(turret(&engine, 5).grant_matches(engine.active.as_ref().unwrap()));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Walking,
    AtTheExit,
    Yielding,
}

/// [`staffed`] with the crew of hospital 5 at `step`, and the time.
fn crew_at(step: Step) -> (World, u16, u64) {
    match step {
        Step::Walking => {
            let mut engine = staffed(2, &[(16, 5., 20.), (17, 5., 50.)]);
            destroy(&mut engine, 6);
            run(&mut engine, 1000, 2000, |_| false);
            assert_eq!(walker(&engine, 5), Some(FIRST));
            (engine, FIRST, 2000)
        }
        Step::AtTheExit => (waiting_at_the_exit(), FIRST, 1050),
        Step::Yielding => {
            let mut engine = staffed(2, &[(16, 22., 20.), (17, 5., 50.)]);
            destroy(&mut engine, 6);
            run(&mut engine, 1000, 1100, |_| false);
            assert_eq!(gunner(&engine, 5), Some(FIRST));
            walk(&mut engine, 4.);
            tick(&mut engine, 1150);
            assert_eq!(bot_seat(&engine, FIRST), Some(1));
            (engine, FIRST, 1150)
        }
    }
}

const STEPS: [Step; 3] = [Step::Walking, Step::AtTheExit, Step::Yielding];

/// Review Focus 5
#[test]
fn a_turret_wrecked_at_any_step_ends_the_duty() {
    for step in STEPS {
        let (mut engine, bot, now) = crew_at(step);
        let boarded = records(&engine, "bot_crew_boarded").len();
        wreck(&mut engine);
        tick(&mut engine, now + 50);
        assert!(at_work(&engine, bot), "{step:?}");
        assert_eq!(bot_seat(&engine, bot), None);
        assert_eq!(
            crew_rows(&engine, "bot_crew_released"),
            [(5, bot, "gun_unavailable".into())],
            "{step:?}"
        );
        // It is back at its own work within two seconds.
        let works = |engine: &World| {
            let bot = &engine.bot_registry.bots[&bot];
            bot.task.objective == Some(LANE) && bot.target.pending_move.is_some()
        };
        let back = run(&mut engine, now + 100, now + 2000, works);
        assert!(back.is_some(), "{step:?}");
        // No bot goes near the dead gun.
        let written = records(&engine, "bot_crew_assigned").len();
        for ms in (now + 2050..now + 30_000).step_by(250) {
            tick(&mut engine, ms);
            assert!(!turret(&engine, 5).has_grant());
            assert!(matches!(duty(&engine), Duty::Open { .. }));
        }
        assert_eq!(records(&engine, "bot_crew_assigned").len(), written);
        assert_eq!(records(&engine, "bot_crew_boarded").len(), boarded);
        // Once it is restored the post is manned again.
        walk_to(&mut engine, [55., 0., 5.]);
        engine.bunker_world.as_mut().unwrap().reset();
        destroy(&mut engine, 6);
        let manned = |engine: &World| gunner(engine, 5).is_some();
        let again = run(&mut engine, now + 30_050, now + 60_000, manned);
        assert!(again.is_some(), "{step:?}: {:?}", duty(&engine));
    }
}

/// Review Focus 4
#[test]
fn a_reset_or_a_new_map_forgets_every_post() {
    type Reset = fn(&mut World);
    let resets: [(&str, Reset); 2] = [
        ("the world is cleared", |engine| engine.clear_bot_world()),
        ("the objectives start anew", |engine| {
            engine.reset_objective_world();
        }),
    ];
    for (what, reset) in resets {
        for step in STEPS {
            let (mut engine, bot, now) = crew_at(step);
            reset(&mut engine);
            assert_eq!(engine.bot_crews, Crews::default(), "{what}, {step:?}");
            assert!(!turret(&engine, 5).has_grant());
            for bot in engine.bot_registry.bots.values() {
                assert!(!bot.on_crew_duty(), "{what}, {step:?}");
            }
            if let Some(left) = engine.bot_registry.bots.get(&bot) {
                assert!(left.target.pending_move.is_none(), "{what}, {step:?}");
            }
            // Until the next match nothing makes a post. Then it starts anew.
            engine.match_started = false;
            tick(&mut engine, now + 50);
            assert_eq!(engine.bot_crews, Crews::default());
            engine.match_started = true;
            tick(&mut engine, now + 100);
            assert_eq!(engine.bot_crews.posts.len(), 2);
            assert!(
                engine
                    .bot_crews
                    .posts
                    .iter()
                    .all(|post| post.refused.is_empty())
            );
        }
    }
}

#[test]
fn a_joining_player_who_replaces_the_walker_leaves_no_stale_post() {
    for step in STEPS {
        let (mut engine, bot, now) = crew_at(step);
        walk_to(&mut engine, [55., 0., 5.]);
        engine.retire_bot_for_human(bot, at(now + 10), 1).unwrap();
        tick(&mut engine, now + 50);
        assert!(
            post(&engine, 5)
                .duty
                .crew()
                .is_none_or(|crew| crew.bot != bot)
        );
        assert_eq!(
            crew_rows(&engine, "bot_crew_released"),
            [(5, bot, "removed".into())],
            "{step:?}"
        );
        assert!(!turret(&engine, 5).has_grant());
        // Another bot has the post before long.
        for ms in (now + 100..now + 11_000).step_by(50) {
            tick(&mut engine, ms);
        }
        let next = records(&engine, "bot_crew_assigned").pop().unwrap();
        assert_eq!(next["object_index"], FIRST + 1, "{step:?}");
    }
}

#[test]
fn a_walk_ends_with_the_bots_life_side_or_match() {
    type End = fn(&mut World, u16);
    let ends: [(&str, End); 5] = [
        ("died", |engine, bot| {
            let generation = bot_life(engine, bot);
            let dead = replication::CharacterDamage {
                health_quarter_points: 0,
                ..bot_registry::initial_damage()
            };
            engine
                .commit_bot_damage(bot, generation, dead, at(1000))
                .unwrap();
        }),
        ("side_changed", |engine, bot| {
            let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
            bot.target.squad = replication::SquadAddress::from_index(1).unwrap();
        }),
        ("dev_hold", |engine, bot| {
            engine.bot_registry.bots.get_mut(&bot).unwrap().dev_held = true;
        }),
        ("match_ended", |engine, _| end_match(engine)),
        ("other_work", |engine, bot| {
            engine
                .bot_registry
                .bots
                .get_mut(&bot)
                .unwrap()
                .task
                .operator = true;
        }),
    ];
    for (reason, end) in ends {
        let (mut engine, bot, now) = crew_at(Step::Walking);
        end(&mut engine, bot);
        tick(&mut engine, now + 50);
        let held = &engine.bot_registry.bots[&bot];
        assert!(
            !held.crew_walk && held.target.pending_move.is_none(),
            "{reason}"
        );
        assert_eq!(
            crew_rows(&engine, "bot_crew_released"),
            [(5, bot, reason.into())]
        );
        let written = engine.writer.len();
        tick(&mut engine, now + 100);
        assert_eq!(
            crew_rows(&engine, "bot_crew_released").len(),
            1,
            "once: {reason}"
        );
        if reason == "match_ended" {
            assert_eq!(engine.writer.len(), written);
            assert!(matches!(duty(&engine), Duty::Open { .. }));
        }
    }
    // A bot of the other side does not stay seated either.
    let (mut engine, bot, now) = crew_at(Step::Yielding);
    let held = engine.bot_registry.bots.get_mut(&bot).unwrap();
    held.target.squad = replication::SquadAddress::from_index(1).unwrap();
    tick(&mut engine, now + 50);
    assert_eq!(bot_seat(&engine, bot), None);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, bot, "side_changed".into())]
    );
}

#[test]
fn a_gun_with_no_grants_left_for_bots_sends_for_nobody() {
    let spend = |engine: &mut World| {
        let world = engine.bunker_world.as_mut().unwrap();
        let turret = world.hospital_turrets.get_mut(&5).unwrap();
        while let Ok((mut next, _)) = turret.mount_bot(1, 1) {
            next.revoke();
            *turret = next;
        }
    };
    let mut engine = staffed(2, &DEFENDERS);
    destroy(&mut engine, 6);
    spend(&mut engine);
    let written = engine.writer.len();
    for ms in (1000..200_000).step_by(250) {
        tick(&mut engine, ms);
        assert_eq!(open_from(&engine), NEVER);
    }
    assert_eq!(engine.writer.len(), written, "nothing to say");
    // Spent under a bot's feet, it turns back once.
    let (mut engine, bot, now) = crew_at(Step::Walking);
    spend(&mut engine);
    for ms in (now + 50..now + 100_000).step_by(250) {
        tick(&mut engine, ms);
        assert_eq!(open_from(&engine), NEVER);
    }
    assert!(at_work(&engine, bot));
    assert_eq!(records(&engine, "bot_crew_assigned").len(), 1);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, bot, "gun_unavailable".into())]
    );
    // The turret's next reset brings bots back.
    engine.bunker_world.as_mut().unwrap().reset();
    tick(&mut engine, 300_000);
    tick(&mut engine, 310_250);
    assert!(walker(&engine, 5).is_some());
}

#[test]
fn a_bot_seated_by_request_has_the_post_and_no_second_one_is_sent() {
    // Seated before the match's posts are made, and after.
    for posts_first in [false, true] {
        let mut engine = staffed(2, &DEFENDERS);
        destroy(&mut engine, 6);
        // Not yet at match start.
        engine.match_started = posts_first;
        if posts_first {
            destroy(&mut engine, 5);
            tick(&mut engine, 850);
            engine.bunker_world.as_mut().unwrap().reset();
            destroy(&mut engine, 6);
        }
        man(&mut engine, 25, 900);
        engine.match_started = true;
        for ms in (1000..60_000).step_by(250) {
            tick(&mut engine, ms);
            assert_eq!(gunner(&engine, 5), Some(25));
        }
        assert!(records(&engine, "bot_crew_assigned").is_empty());
        assert_eq!(engine.bot_crews.posts.len(), 2);
    }
}

#[test]
fn a_walker_waits_for_a_client_that_is_too_far_behind() {
    let (mut engine, bot, now) = crew_at(Step::AtTheExit);
    walk_to(&mut engine, [55., 0., 5.]);
    let client = join(&mut engine, OTHERS);
    let backlogged = &mut engine
        .peers
        .get_mut(&client)
        .unwrap()
        .replication_backlogged;
    *backlogged = true;
    for ms in (now + 50..now + 20_000).step_by(50) {
        tick(&mut engine, ms);
        assert_eq!(walker(&engine, 5), Some(bot));
    }
    let code = "hospital_turret_publication_budget_exceeded";
    assert_eq!(refusals(&engine), [refused("sent_to_gun", code)]);
    engine.peers.remove(&client);
    tick(&mut engine, now + 20_000);
    assert_eq!(gunner(&engine, 5), Some(bot));
}

/// What a step that is not recorded must leave as it was.
fn whole(engine: &World) -> impl PartialEq + std::fmt::Debug + use<> {
    let bots: Vec<_> = engine
        .bot_registry
        .bots
        .iter()
        .map(|(&index, bot)| {
            (
                index,
                bot.crew_walk,
                bot.move_attempted,
                bot.target.registry_move_destination(),
            )
        })
        .collect();
    (look(engine), bots, engine.bot_crews.clone())
}

#[test]
fn a_step_that_cannot_be_recorded_is_not_taken() {
    type Prepare = fn() -> (World, u64);
    let steps: [(&str, Prepare); 7] = [
        ("bot_crew_assigned", || {
            let mut engine = staffed(2, &[(16, 5., 20.)]);
            engine.match_started = false;
            tick(&mut engine, 900);
            engine.match_started = true;
            engine.build_posts();
            (engine, 1000)
        }),
        ("bot_crew_boarded", || {
            let (mut engine, _, now) = crew_at(Step::AtTheExit);
            walk_to(&mut engine, [55., 0., 5.]);
            (engine, now + 50)
        }),
        ("bot_crew_yielded", || {
            let (mut engine, _, now) = crew_at(Step::Yielding);
            walk_to(&mut engine, [55., 0., 5.]);
            tick(&mut engine, now + 10_050);
            assert!(gunner(&engine, 5).is_some());
            walk(&mut engine, 4.);
            (engine, now + 10_100)
        }),
        ("bot_crew_returned", || {
            let (mut engine, _, now) = crew_at(Step::Yielding);
            walk_to(&mut engine, [55., 0., 5.]);
            (engine, now + 10_050)
        }),
        ("bot_crew_released", || {
            let (mut engine, bot, now) = crew_at(Step::Walking);
            let ordered = squad(&engine, bot);
            order(&mut engine, ordered);
            (engine, now + 50)
        }),
        ("bot_crew_unreachable", || {
            let mut engine = staffed(2, &[]);
            destroy(&mut engine, 6);
            tick(&mut engine, 1000);
            (engine, 11_000)
        }),
        ("bot_crew_exit_closed", || {
            let mut engine = behind_the_shell(&[(16, 40., 20.5)]);
            engine.build_posts();
            let mut now = 1000;
            while engine.bot_crews.posts[0].way.stopped_at.is_none() {
                run(&mut engine, now, now, |_| false);
                now += 50;
            }
            // Long enough ago for the next stop to count.
            engine.bot_crews.posts[0].way.stopped_at.as_mut().unwrap().1 = at(0);
            let stopped = run(&mut engine, now, 9000, |engine| {
                engine.bot_crews.posts[0].way.stopped_since.is_none() && is_blocked(engine, FIRST)
            });
            (engine, stopped.unwrap() + 50)
        }),
    ];
    for (op, prepare) in steps {
        let (mut engine, now) = prepare();
        let before = whole(&engine);
        let (limit, rows) = (engine.max_log, records(&engine, op).len());
        engine.max_log = engine.written;
        let refused = engine.tick_bot_crews(at(now), 1);
        assert_eq!(refused, Err("log_limit_reached"), "{op}");
        assert_eq!(whole(&engine), before, "{op}");
        (engine.max_log, engine.failed) = (limit, false);
        tick(&mut engine, now);
        assert_eq!(records(&engine, op).len(), rows + 1, "{op}");
    }
}

/// The last walk before a gun rests writes two records.
#[test]
fn a_walk_whose_second_record_fails_is_not_over() {
    type Prepare = fn() -> World;
    let ends: [(&str, Prepare); 3] = [
        ("no_progress", || {
            let mut engine = staffed(2, &[(16, 18., 30.), (17, 18., 32.), (18, 18., 34.)]);
            destroy(&mut engine, 6);
            engine
        }),
        ("gun_refused", || {
            let bots = [
                (16, 22., 20.),
                (17, 22., 21.),
                (18, 21., 20.),
                (19, 5., 50.),
            ];
            let mut engine = staffed(2, &bots);
            destroy(&mut engine, 6);
            engine.seat_bot(23, 5, 0, "test", at(900), 1).unwrap();
            engine
        }),
        ("exits_closed", || {
            let mut engine = behind_the_shell(&[(16, 40., 20.5), (17, 40., 21.)]);
            obstruct(&mut engine, &[[25.7, 19., 26., 22.], [25., 33., 31., 33.3]]);
            engine
        }),
    ];
    for (reason, prepare) in ends {
        // Only these bots move by themselves.
        let moves = reason == "exits_closed";
        let until = |engine: &mut World, end: u64| {
            for ms in (1000..end).step_by(50) {
                if moves {
                    run(engine, ms, ms, |_| false);
                } else {
                    tick(engine, ms);
                }
            }
        };
        let mut engine = prepare();
        let mut now = 1000;
        while records(&engine, "bot_crew_unreachable").is_empty() {
            if moves {
                run(&mut engine, now, now, |_| false);
            } else {
                tick(&mut engine, now);
            }
            now += 50;
            assert!(now < 60_000, "{reason}");
        }
        now -= 50;
        let log = String::from_utf8(engine.writer.clone()).unwrap();
        let before_last: Vec<_> = log
            .split_inclusive('\n')
            .take_while(|line| !line.contains("\"bot_crew_unreachable\""))
            .collect();
        // What the crews wrote in that tick before their last record.
        let tick_ms = format!("\"timestamp_ms\":{now},");
        let crews = before_last
            .iter()
            .rev()
            .take_while(|line| line.contains("\"op\":\"bot_crew_") && line.contains(&tick_ms));
        let room = crews.map(|line| line.len()).sum::<usize>();
        assert!(before_last.last().unwrap().contains("bot_crew_released"));
        let mut engine = prepare();
        until(&mut engine, now);
        let before = whole(&engine);
        let released = records(&engine, "bot_crew_released").len();
        // Room for all but the last record, counted from this run's own log:
        // other records hold measured times, so the two logs differ in length.
        engine.max_log = (engine.writer.len() + room) as u64;
        let refused = engine.tick_bot_crews(at(now), 1);
        assert_eq!(refused, Err("log_limit_reached"), "{reason}");
        let rows = records(&engine, "bot_crew_released");
        assert_eq!(rows.len(), released + 1, "{reason}");
        assert_eq!(rows[released]["reason"], reason);
        assert_eq!(whole(&engine), before, "{reason}");
    }
}

/// Put `bot` at `to`, on foot, with nothing begun there.
fn put(engine: &mut World, bot: u16, to: [f32; 3]) {
    stand_walker(engine, bot, to);
    let target = &mut engine.bot_registry.bots.get_mut(&bot).unwrap().target;
    target.stop_registry_move();
    target.runtime.as_mut().unwrap().navigation_waypoint = 0;
}

#[test]
fn bots_that_cannot_walk_there_now_use_up_no_try_and_may_go_later() {
    // Three stand on a ledge, or off the mesh, and are the first choice: they
    // began their lives at the bunker. The fourth is on the bunker's floor.
    let ledges = [
        [[5., 50.], [6., 50.], [7., 50.]],
        [[5., 5.], [6., 5.], [7., 5.]],
    ];
    for ledge in ledges {
        let mut bots: Vec<_> = (16..)
            .zip(ledge)
            .map(|(squad, [x, z])| (squad, x, z))
            .collect();
        bots.push((19, 28., 28.));
        let mut engine = staffed_on(2, &bots, ISLAND);
        destroy(&mut engine, 6);
        for bot in 20..23 {
            engine.bot_registry.bots.get_mut(&bot).unwrap().life_spawn = Some(1);
        }
        tick(&mut engine, 1000);
        assert_eq!(walker(&engine, 5), Some(23), "at the first look");
        assert!(post(&engine, 5).failures.is_empty() && post(&engine, 5).unfit.is_empty());
        // Without it nobody can go, however often the post looks.
        order(&mut engine, 19);
        for ms in (1050..60_000).step_by(50) {
            tick(&mut engine, ms);
            assert!(open_from(&engine) <= at(ms), "no rest");
        }
        // One of them gets down.
        put(&mut engine, 21, [28., 0.005, 27.]);
        tick(&mut engine, 60_250);
        assert_eq!(walker(&engine, 5), Some(21));
        assert_eq!(records(&engine, "bot_crew_assigned").len(), 2);
    }
}

/// The records of guns left empty: reason, when, candidates and how many of
/// them dropped out for each cause.
fn empty(engine: &World) -> Vec<(String, u64, u64, serde_json::Value)> {
    records(engine, "bot_crew_unreachable")
        .iter()
        .map(|row| {
            assert_eq!(row["bunker_index"], 5);
            (
                row["reason"].as_str().unwrap().to_owned(),
                row["timestamp_ms"].as_u64().unwrap(),
                row["candidates"].as_u64().unwrap(),
                row["dropped"].clone(),
            )
        })
        .collect()
}

/// Tick every 50 ms from `from` until just before `to`.
fn ticks(engine: &mut World, from: u64, to: u64) {
    for ms in (from..to).step_by(50) {
        tick(engine, ms);
    }
}

/// Nobody asked for this move yet, so it waits rather than cost a client its
/// connection.
#[test]
fn a_gunner_makes_way_only_once_every_client_has_room_for_it() {
    let (mut engine, bot) = manned(2);
    let id = join(&mut engine, OTHERS);
    engine.bot_registry.known_for_test(&id).insert(bot);
    let peer = engine.peers.get_mut(&id).unwrap();
    peer.pending_shared.clear();
    let limit = peer.shared_queue_limit;
    peer.pending_shared.extend(vec![Vec::new(); limit]);
    walk(&mut engine, 1.);
    ticks(&mut engine, 1000, 1200);
    assert!(!engine.peers[&id].replication_backlogged);
    assert_eq!(engine.peers[&id].pending_shared.len(), limit);
    assert_eq!(bot_seat(&engine, bot), Some(0));
    assert_eq!(records(&engine, "bot_seat_refused").len(), 1, "said once");
    // One place is enough.
    let peer = engine.peers.get_mut(&id).unwrap();
    peer.pending_shared.pop_front();
    tick(&mut engine, 1200);
    assert_eq!(bot_seat(&engine, bot), Some(1));
    let peer = &engine.peers[&id];
    assert_eq!(peer.pending_shared.len(), limit);
    assert!(!peer.replication_backlogged);
}

#[test]
fn a_gun_nobody_can_be_sent_to_says_why_once() {
    type Change = fn(&mut World);
    let floor: &[[f32; 4]] = &[[1., 1., 59., 59.]];
    let cases: [(&str, &[[f32; 4]], Change); 9] = [
        ("no_navmesh", floor, |engine| engine.navmesh_world = None),
        ("dead", floor, |engine| {
            for bot in engine.bot_registry.bots.values_mut() {
                bot.health = 0;
            }
        }),
        ("busy", floor, |engine| {
            for bot in engine.bot_registry.bots.values_mut() {
                bot.task.operator = true;
            }
        }),
        ("squad_order", floor, |engine| {
            order(engine, 16);
            order(engine, 17);
        }),
        ("too_far", floor, |engine| {
            place_exit(engine, 5, [20., 0., 190.])
        }),
        // Whatever else they do.
        ("too_far", floor, |engine| {
            place_exit(engine, 5, [20., 0., 190.]);
            order(engine, 16);
            engine.bot_registry.bots.get_mut(&21).unwrap().task.operator = true;
        }),
        ("no_exit_on_foot", ISLAND, |_| {}),
        ("off_navmesh", &[[15., 15., 30., 30.]], |_| {}),
        ("no_bots", floor, |engine| engine.bot_registry.bots.clear()),
    ];
    for (reason, patches, change) in cases {
        let mut engine = staffed_on(2, &[(16, 5., 50.), (17, 6., 50.), (0, 55., 55.)], patches);
        destroy(&mut engine, 6);
        change(&mut engine);
        ticks(&mut engine, 1000, 11_000);
        assert_eq!(empty(&engine), [], "{reason}: not at once");
        let written = engine.writer.len();
        ticks(&mut engine, 11_000, 60_000);
        let (candidates, dropped) = if reason == "no_bots" {
            (0, json!({}))
        } else {
            (2, json!({reason:2}))
        };
        assert_eq!(
            empty(&engine),
            [(reason.to_owned(), 11_000, candidates, dropped)]
        );
        // That is all there is to say.
        let line = std::str::from_utf8(&engine.writer[written..]).unwrap();
        assert_eq!(line.lines().count(), 1, "{reason}");
        assert_eq!(
            records(&engine, "bot_crew_unreachable")[0]["open_ms"],
            10_000
        );
    }
}

#[test]
fn a_gun_whose_last_bots_all_failed_says_so() {
    // Fewer than three, so the post does not rest.
    let bots = [(16, 5., 50.), (17, 6., 50.)];
    let mut engine = staffed(2, &bots);
    destroy(&mut engine, 6);
    ticks(&mut engine, 1000, 60_000);
    let [(reason, when, 2, dropped)] = &empty(&engine)[..] else {
        panic!("{:?}", empty(&engine))
    };
    assert_eq!((&reason[..], dropped), ("barred", &json!({"barred":2})));
    assert!((23_000..=24_000).contains(when), "{when}");
    let row = &records(&engine, "bot_crew_unreachable")[0];
    assert_eq!(row["barred_for"], json!({"no_progress":2}));
}

#[test]
fn an_empty_gun_speaks_again_when_the_reason_changes_or_after_it_was_manned() {
    let mut engine = staffed(2, &[(16, 5., 50.), (17, 6., 50.), (18, 7., 50.)]);
    destroy(&mut engine, 6);
    let busy = |engine: &mut World, bots: &[u16]| {
        for (id, bot) in &mut engine.bot_registry.bots {
            bot.task.operator = bots.contains(id);
        }
        let ordered = &mut engine.bot_registry.director.squad_orders.ordered;
        *ordered = (16..19)
            .filter(|squad| !bots.contains(&(squad + 4)))
            .collect();
    };
    let reasons = |engine: &World| -> Vec<(String, u64)> {
        let rows = empty(engine).into_iter();
        rows.map(|(reason, when, ..)| (reason, when)).collect()
    };
    busy(&mut engine, &[20, 21]);
    ticks(&mut engine, 1000, 20_000);
    let row = &empty(&engine)[0];
    assert_eq!(
        (&row.0[..], &row.3),
        ("busy", &json!({"busy":2,"squad_order":1}))
    );
    // Other counts are no other reason.
    busy(&mut engine, &[20, 21, 22]);
    ticks(&mut engine, 20_000, 30_000);
    assert_eq!(reasons(&engine).len(), 1);
    busy(&mut engine, &[20]);
    ticks(&mut engine, 30_000, 40_000);
    let mut expected = vec![("busy".to_owned(), 11_000), ("squad_order".into(), 30_000)];
    assert_eq!(reasons(&engine), expected);
    // Back and forth every second: one record in 10 seconds at most.
    for second in 40..80 {
        let who: &[u16] = if second % 2 == 0 { &[20, 21] } else { &[20] };
        busy(&mut engine, who);
        ticks(&mut engine, second * 1000, second * 1000 + 1000);
    }
    let rows = reasons(&engine);
    assert!(rows.len() > 2 && rows.len() <= 6, "{rows:?}");
    for pair in rows.windows(2) {
        assert!(pair[1].1 - pair[0].1 >= 10_000, "{rows:?}");
        assert_ne!(pair[1].0, pair[0].0);
    }
    // Manned and empty again: the same reason is news.
    busy(&mut engine, &[20, 21]);
    ticks(&mut engine, 80_000, 95_000);
    expected = reasons(&engine);
    assert_eq!(expected.last().unwrap().0, "busy");
    man(&mut engine, 22, 95_000);
    tick(&mut engine, 95_050);
    // The fixture's order takes the gunner away at once.
    assert_eq!(bot_seat(&engine, 22), None);
    ticks(&mut engine, 95_100, 130_000);
    let rows = reasons(&engine);
    assert_eq!(rows.len(), expected.len() + 1, "{rows:?}");
    // The post opened after 10 seconds, and was empty for 10 more.
    let (reason, when) = rows.last().unwrap();
    assert_eq!(reason, "busy");
    assert!((115_000..=115_300).contains(when), "{when}");

    // So it is after a bot that went by itself.
    let mut engine = staffed(2, &[(16, 22., 20.)]);
    destroy(&mut engine, 6);
    let operator = |engine: &mut World, on: bool| {
        let bot = engine.bot_registry.bots.get_mut(&FIRST).unwrap();
        bot.task.operator = on;
    };
    operator(&mut engine, true);
    ticks(&mut engine, 1000, 20_000);
    operator(&mut engine, false);
    ticks(&mut engine, 20_000, 21_000);
    assert_eq!(gunner(&engine, 5), Some(FIRST));
    order(&mut engine, 16);
    tick(&mut engine, 21_000);
    let orders = &mut engine.bot_registry.director.squad_orders;
    orders.ordered.clear();
    operator(&mut engine, true);
    ticks(&mut engine, 21_050, 60_000);
    let rows = reasons(&engine);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|(reason, _)| reason == "busy"));
}

#[test]
fn a_gun_that_is_kept_free_resting_or_wrecked_is_not_unreachable() {
    type Change = fn(&mut World);
    let cases: [(&str, Change); 3] = [
        ("a player is aboard", |engine| {
            board(engine, 5, 3, 900);
        }),
        ("a player has the gun", |engine| {
            board(engine, 5, 0, 900);
        }),
        ("wrecked", wreck),
    ];
    for (what, change) in cases {
        let mut engine = staffed(2, &[]);
        destroy(&mut engine, 6);
        change(&mut engine);
        ticks(&mut engine, 1000, 40_000);
        assert_eq!(empty(&engine), [], "{what}");
    }
    // The time it was not to be had does not count.
    let mut engine = staffed(2, &[]);
    destroy(&mut engine, 6);
    ticks(&mut engine, 1000, 9_000);
    board(&mut engine, 5, 3, 9_010);
    ticks(&mut engine, 9_050, 12_000);
    leave(&mut engine, 12_010);
    walk_to(&mut engine, [55., 0., 5.]);
    ticks(&mut engine, 12_050, 22_000);
    assert_eq!(empty(&engine), []);
    ticks(&mut engine, 22_000, 23_000);
    assert_eq!(empty(&engine).len(), 1);
    // Nor does it before the match, or once it is decided.
    let mut engine = staffed(2, &[]);
    engine.match_started = false;
    ticks(&mut engine, 1000, 30_000);
    engine.match_started = true;
    ticks(&mut engine, 30_000, 35_000);
    end_match(&mut engine);
    ticks(&mut engine, 35_000, 60_000);
    assert_eq!(empty(&engine), []);
    let mut engine = staffed(2, &[]);
    destroy(&mut engine, 6);
    ticks(&mut engine, 1000, 9_000);
    engine.match_started = false;
    ticks(&mut engine, 9_000, 12_000);
    engine.match_started = true;
    ticks(&mut engine, 12_000, 22_000);
    assert_eq!(empty(&engine), []);
    ticks(&mut engine, 22_000, 23_000);
    assert_eq!(empty(&engine).len(), 1);
}

#[test]
fn a_bot_refused_at_the_gun_names_the_code_and_has_failed() {
    let bots = [
        (16, 22., 20.),
        (17, 22., 21.),
        (18, 21., 20.),
        (19, 5., 50.),
    ];
    let mut engine = staffed(2, &bots);
    destroy(&mut engine, 6);
    // A bot no post knows of keeps the gun.
    engine.seat_bot(23, 5, 0, "test", at(900), 1).unwrap();
    ticks(&mut engine, 1000, 60_000);
    let released: Vec<_> = records(&engine, "bot_crew_released")
        .iter()
        .map(|row| (row["reason"].clone(), row["code"].clone()))
        .collect();
    let refused = (json!("gun_refused"), json!("bot_seat_occupied"));
    assert_eq!(released, vec![refused; 3]);
    // The next one leaves the gun 10 seconds, and does not wait at the bunker.
    let sent: Vec<_> = records(&engine, "bot_crew_assigned")
        .iter()
        .map(|row| row["timestamp_ms"].as_u64().unwrap())
        .collect();
    assert_eq!(sent.len(), 3);
    assert!(
        sent.windows(2).all(|pair| pair[1] - pair[0] >= 10_000),
        "{sent:?}"
    );
    let [rest] = &records(&engine, "bot_crew_unreachable")[..] else {
        panic!("one rest")
    };
    assert_eq!(rest["rest_ms"], 60_000);
    let failures = rest["failures"].as_array().unwrap();
    assert_eq!(failures.len(), 3);
    assert!(failures.iter().all(|f| f["reason"] == "bot_seat_occupied"));
    // The other reasons for a release have no code.
    let (mut engine, _, now) = crew_at(Step::Walking);
    wreck(&mut engine);
    tick(&mut engine, now + 50);
    let row = records(&engine, "bot_crew_released").pop().unwrap();
    assert_eq!(
        (&row["reason"], row.get("code")),
        (&json!("gun_unavailable"), None)
    );
}

#[test]
fn a_bot_is_chosen_by_where_it_is_not_by_where_its_life_began() {
    // `target.position` is where it last was placed: walking moves the body.
    let begun = |engine: &mut World, bot: u16, at: [f32; 3]| {
        let target = &mut engine.bot_registry.bots.get_mut(&bot).unwrap().target;
        target.position = position(at);
    };
    // Born 200 m away, it is 47 m from the gun now.
    let mut engine = staffed(2, &[(16, 22., 57.)]);
    destroy(&mut engine, 6);
    begun(&mut engine, FIRST, [22., 0., 220.]);
    tick(&mut engine, 1000);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    // Born beside the gun, it is 200 m away now.
    let mut engine = staffed(2, &[(16, 22., 220.)]);
    destroy(&mut engine, 6);
    begun(&mut engine, FIRST, [22., 0., 22.]);
    ticks(&mut engine, 1000, 12_000);
    let [(reason, ..)] = &empty(&engine)[..] else {
        panic!("{:?}", empty(&engine))
    };
    assert_eq!(reason, "too_far");
    // And the nearest is the one nearest now.
    let mut engine = staffed(2, &[(16, 22., 40.), (17, 22., 30.)]);
    destroy(&mut engine, 6);
    begun(&mut engine, FIRST, [22., 0., 22.]);
    tick(&mut engine, 1000);
    assert_eq!(walker(&engine, 5), Some(FIRST + 1));
}

/// Whether `bot` is walking along its route.
fn follows_route(engine: &World, bot: u16) -> bool {
    let target = &engine.bot_registry.bots[&bot].target;
    let moving = matches!(
        target.runtime.unwrap().phase,
        development_target::BotPhase::Relocating
    );
    moving && target.pending_move.is_some()
}

/// Whether `bot` was stopped by something in its way. Its route is still there.
fn is_blocked(engine: &World, bot: u16) -> bool {
    let target = &engine.bot_registry.bots[&bot].target;
    let aborted = target.runtime.unwrap().navmesh_state.navigation_aborted;
    let stopped = aborted && !follows_route(engine, bot);
    assert!(!stopped || target.registry_route_remaining().is_some());
    stopped
}

/// Put `slabs` in the way of bodies, where the navmesh does not know of them.
fn obstruct(engine: &mut World, slabs: &[[f64; 4]]) {
    engine.collision_world = Some(world(engine.map_name(), slabs));
}

/// [`run`] while noting when the way of the bot walking to hospital 5 is
/// planned.
fn plans(
    engine: &mut World,
    from: u64,
    to: u64,
    done: impl Fn(&World) -> bool,
) -> (Option<u64>, Vec<u64>) {
    let mut plans = Vec::new();
    for ms in (from..=to).step_by(50) {
        let before = post(engine, 5).way.clone();
        let ended = run(engine, ms, ms, &done);
        let way = &post(engine, 5).way;
        if way.set_out != before.set_out
            || (way.stopped_since.is_none() && before.stopped_since.is_some())
        {
            plans.push(ms);
        }
        if ended.is_some() {
            return (ended, plans);
        }
    }
    (None, plans)
}

/// The gun is 8 m away and 70 m to walk: how near a bot is as the crow flies
/// says nothing about its progress.
const HAIRPIN: &[[f32; 4]] = &[
    [15., 26., 59., 30.],
    [55., 18., 59., 30.],
    [15., 18., 59., 22.],
];

/// A walk along the [`HAIRPIN`] that has just been blocked halfway along the
/// first leg, and when. With `crowd`, another bot stands beside the walker, so
/// its stops do not count.
fn blocked_halfway(crowd: bool) -> (World, u64) {
    let mut bots = vec![(16, 22., 28.)];
    bots.extend(crowd.then_some((0, 38.9, 25.9)));
    let mut engine = staffed_on(2, &bots, HAIRPIN);
    destroy(&mut engine, 6);
    if let Some(other) = engine.bot_registry.bots.get_mut(&(FIRST + 1)) {
        other.dev_held = true;
    }
    obstruct(&mut engine, &[[40., 24., 41., 32.]]);
    let blocked = run(&mut engine, 1000, 9000, |engine| is_blocked(engine, FIRST)).unwrap();
    (engine, blocked)
}

#[test]
fn a_blocked_walk_is_planned_again_and_goes_on_when_the_way_is_clear() {
    for crowd in [false, true] {
        let clear_after = 2000;
        let (mut engine, blocked) = blocked_halfway(crowd);
        // The way before may have seemed much shorter. This one is followed for
        // more than six seconds before so little of it is left.
        let Duty::Walking {
            best_distance_m, ..
        } = &mut engine.bot_crews.posts[0].duty
        else {
            panic!()
        };
        *best_distance_m = best_distance_m.min(3.);
        let (_, tried) = plans(&mut engine, blocked + 50, blocked + clear_after, |_| false);
        assert_eq!(tried, [blocked + 1050], "{blocked}");
        obstruct(&mut engine, &[]);
        let done = run(&mut engine, blocked + clear_after + 50, 60_000, |engine| {
            gunner(engine, 5).is_some()
        });
        assert!(done.is_some_and(|ms| ms > blocked + 7000), "{done:?}");
        assert_eq!(records(&engine, "bot_crew_assigned").len(), 1);
        assert!(records(&engine, "bot_crew_released").is_empty());
        assert!(records(&engine, "bot_crew_exit_closed").is_empty());
        assert!(records(&engine, "bot_crew_unreachable").is_empty());
    }
}

#[test]
fn a_walk_stopped_again_and_again_is_planned_less_often_and_ends_after_90_seconds() {
    let (mut engine, blocked) = blocked_halfway(true);
    let gone = |engine: &World| walker(engine, 5).is_none();
    let (gone, tried) = plans(&mut engine, blocked + 50, 120_000, gone);
    assert_eq!(gone, Some(91_000), "it set out at 1000");
    // Each time it takes up to 1.3 s until it has stopped again.
    let gaps: Vec<_> = tried.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(tried[0], blocked + 1050);
    assert!((2000..=3300).contains(&gaps[0]), "{gaps:?}");
    assert!(
        gaps[1..].iter().all(|gap| (4000..=5300).contains(gap)),
        "{gaps:?}"
    );
    assert!(records(&engine, "bot_crew_exit_closed").is_empty());
    // It has failed, as any bot that got no nearer.
    assert!(at_work(&engine, FIRST));
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, FIRST, "no_progress".into())]
    );
    assert_eq!(post(&engine, 5).unfit.len(), 1);
}

#[test]
fn a_walk_that_got_five_metres_nearer_is_soon_planned_again() {
    // Once the way is clear something else is, 10 m or 3 m farther on.
    for (next, soon) in [(50., true), (43., false)] {
        let (mut engine, blocked) = blocked_halfway(false);
        run(&mut engine, blocked + 50, blocked + 2000, |_| false);
        obstruct(&mut engine, &[[next, 24., next + 1., 32.]]);
        // Planned a second time, 1 s and then 2 s after a stop.
        let start = blocked + 2050;
        let walks = run(&mut engine, start, start + 4000, |engine| {
            follows_route(engine, FIRST)
        });
        let stopped = run(&mut engine, walks.unwrap() + 50, start + 9000, |engine| {
            is_blocked(engine, FIRST)
        });
        let stopped = stopped.unwrap();
        let (_, tried) = plans(&mut engine, stopped + 50, stopped + 5000, |_| false);
        let wait = tried[0] - stopped;
        assert_eq!(wait, if soon { 1050 } else { 4050 }, "{next}");
    }
}

#[test]
fn a_walk_that_pauses_for_a_fight_or_a_player_is_not_planned_again() {
    let mut engine = staffed_on(2, &[(16, 22., 28.)], HAIRPIN);
    destroy(&mut engine, 6);
    run(&mut engine, 1000, 3000, |_| false);
    assert!(follows_route(&engine, FIRST));
    let fight = |engine: &mut World, from: u64, to: u64| {
        let mut planned = Vec::new();
        for ms in (from..=to).step_by(50) {
            engine.bot_perception.hold_for_test(FIRST, at(ms));
            planned.extend(plans(engine, ms, ms, |_| false).1);
        }
        planned
    };
    assert!(fight(&mut engine, 3050, 12_000).is_empty());
    assert!(follows_route(&engine, FIRST));
    // It goes on along the route it has.
    engine.bot_perception = Default::default();
    let (done, tried) = plans(&mut engine, 12_050, 60_000, |engine| {
        gunner(engine, 5).is_some()
    });
    assert!(done.is_some() && tried.is_empty(), "{done:?} {tried:?}");
    // One that waits for a player at the bunker needs no route.
    let mut engine = waiting_at_the_exit();
    ticks(&mut engine, 1100, 5000);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    assert!(!follows_route(&engine, FIRST));
    assert_eq!(post(&engine, 5).way.stopped_since, None);
}

/// How many bots no route was found for to the gun of hospital `index`.
fn no_routes(engine: &World, index: u16) -> usize {
    let known = engine.bot_crews.unroutable.values();
    known
        .filter(|known| known.hospitals.contains_key(&index))
        .count()
}

#[test]
fn stopped_walks_and_new_ones_share_two_routes_a_tick() {
    let bots = [(16, 5., 50.), (17, 6., 50.), (18, 7., 50.), (19, 8., 50.)];
    let mut engine = staffed_on(2, &bots, MAZE);
    obstruct(&mut engine, &[[20., 46., 21., 54.]]);
    // The other gun is near enough for them, this one is not.
    let blocked = run(&mut engine, 1000, 9000, |engine| {
        walker(engine, 6).is_some_and(|other| is_blocked(engine, other))
    });
    let (blocked, other) = (blocked.unwrap(), walker(&engine, 6).unwrap());
    assert!(walker(&engine, 5).is_none());
    let look_again = |engine: &mut World| {
        let post = &mut engine.bot_crews.posts[0];
        assert_eq!(post.seat, GUN);
        engine.bot_crews.unroutable.clear();
        engine.bot_crews.pick_at = at(0);
    };
    // Not yet: it has stood there for less than a second.
    tick(&mut engine, blocked + 50);
    look_again(&mut engine);
    tick(&mut engine, blocked + 1000);
    assert_eq!(no_routes(&engine, 5), 2);
    look_again(&mut engine);
    tick(&mut engine, blocked + 1050);
    assert!(follows_route(&engine, other));
    assert_eq!(no_routes(&engine, 5), 1);
}

#[test]
fn a_bot_not_yet_tried_goes_before_those_whose_way_was_too_long() {
    // The third is farther off as the crow flies, but has a short way.
    let bots = [(16, 5., 50.), (17, 6., 50.), (18, 57., 30.)];
    let mut engine = staffed_on(2, &bots, MAZE);
    destroy(&mut engine, 6);
    let health = |engine: &mut World, health: u16| {
        engine.bot_registry.bots.get_mut(&22).unwrap().health = health;
    };
    health(&mut engine, 0);
    ticks(&mut engine, 1000, 1050);
    health(&mut engine, 400);
    tick(&mut engine, 6050);
    assert_eq!(walker(&engine, 5), Some(22));
}

/// Both guns at the end of the `MAZE`, and `count` bots in the middle of it, for
/// all of whom the way is a little too long. They stand nearer to both guns than
/// `others`, who come after them and whose way from (57, 30) is short.
fn hopeless(count: u16, others: &[(u16, f32, f32)]) -> World {
    let mut bots: Vec<_> = (0..count)
        .map(|i| {
            let (column, row) = (f32::from(i % 30), f32::from(i / 30));
            (17 + i % 8, 31. + column * 0.1, 39. + row * 0.125)
        })
        .collect();
    bots.extend(others);
    let mut engine = staffed_on(2, &bots, MAZE);
    place_hospital(&mut engine, 6, [14., 1.5, 20.]);
    place_exit(&mut engine, 6, [14., 0., 20.]);
    let mesh = engine.navmesh_world.clone().unwrap();
    for (x, z) in [(31., 39.), (33.9, 39.875)] {
        for exit in [[22., 0., 20.], [16., 0., 20.]] {
            let way = mesh.route([x, 0.005, z], exit, 5.).unwrap().length_m;
            assert!((120.5..142.).contains(&way), "{way}");
        }
    }
    engine
}

#[test]
fn a_bot_whose_way_was_too_long_gets_another_turn_however_many_there_are() {
    // 240 pairs of bot and gun, and 200 routes in five seconds.
    let mut engine = hopeless(120, &[]);
    ticks(&mut engine, 1000, 8000);
    // One has come to where the way is short, though it is no nearer.
    let last = FIRST + 119;
    put(&mut engine, last, [57., 0.005, 30.]);
    ticks(&mut engine, 8000, 15_000);
    assert!(
        [5, 6]
            .map(|index| walker(&engine, index))
            .contains(&Some(last))
    );
}

#[test]
fn a_squads_second_gunner_gets_its_turn_however_many_ways_are_too_long() {
    // The only two bots with a short way are of one squad.
    let mut engine = hopeless(210, &[(16, 57., 30.), (16, 57., 29.)]);
    ticks(&mut engine, 1000, 13_000);
    let mut sent = [5, 6].map(|index| walker(&engine, index));
    sent.sort_unstable();
    assert_eq!(sent, [Some(FIRST + 210), Some(FIRST + 211)]);
}

#[test]
fn a_way_that_is_too_long_takes_one_route_of_a_tick() {
    let mut engine = hopeless(1, &[(16, 57., 30.), (16, 57., 29.)]);
    let health = |engine: &mut World, bots: [u16; 2], health| {
        for bot in bots {
            engine.bot_registry.bots.get_mut(&bot).unwrap().health = health;
        }
    };
    health(&mut engine, [FIRST, FIRST + 2], 0);
    tick(&mut engine, 1000);
    assert_eq!(walker(&engine, 5), Some(FIRST + 1));
    // The first bot's way to the other gun is too long. The tick's second
    // route is for the second gunner of the squad that has one.
    health(&mut engine, [FIRST, FIRST + 2], 400);
    tick(&mut engine, 1250);
    assert_eq!(walker(&engine, 6), Some(FIRST + 2));
}

#[test]
fn an_empty_gun_speaks_while_bots_still_wait_for_their_turn() {
    let mut engine = hopeless(215, &[]);
    ticks(&mut engine, 1000, 11_050);
    let rows = records(&engine, "bot_crew_unreachable");
    assert_eq!(rows.len(), 2);
    for (row, index) in rows.iter().zip([5, 6]) {
        assert_eq!(
            (&row["bunker_index"], &row["open_ms"]),
            (&json!(index), &json!(10_000))
        );
        let count = |why| row["dropped"][why].as_u64().unwrap_or(0);
        assert!(
            count("not_yet_tried") + count("route_too_long") == 215,
            "{row}"
        );
    }
    let waiting = |row: &serde_json::Value| row["dropped"]["not_yet_tried"].is_u64();
    assert!(rows.iter().any(waiting), "{rows:?}");
    // A bot that has just been sent to another gun is not waiting for this one.
    let mut engine = staffed(2, &[(16, 22., 50.)]);
    let health = |engine: &mut World, health: u16| {
        engine.bot_registry.bots.get_mut(&FIRST).unwrap().health = health;
    };
    health(&mut engine, 0);
    ticks(&mut engine, 1000, 30_000);
    health(&mut engine, 400);
    ticks(&mut engine, 30_000, 32_000);
    let reasons: Vec<_> = records(&engine, "bot_crew_unreachable")
        .iter()
        .map(|row| row["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(reasons, ["dead", "dead", "busy"]);
}

/// Hospital 5 with a gun out of reach from the ground and two exits: the one
/// nearer to (40, 20.5) behind a wall the navmesh does not know, 2 m away from
/// it, and an open one.
fn behind_the_shell(bots: &[(u16, f32, f32)]) -> World {
    let mut engine = staffed(2, bots);
    destroy(&mut engine, 6);
    place_hospital(&mut engine, 5, [20., 9., 20.]);
    place_exit(&mut engine, 5, [20., 0., 20.]);
    let exits = [SHUT, OPEN].map(|[x, y, z]| [x - 20., y, z - 20.]);
    place_exits(&mut engine, 5, &exits);
    obstruct(&mut engine, &[[25.7, 19., 26., 22.]]);
    engine
}
const SHUT: [f32; 3] = [24., 0., 20.];
const OPEN: [f32; 3] = [28., 0., 36.];

#[test]
fn an_exit_no_bot_gets_close_enough_to_is_left_for_the_next_one() {
    let bots = [(16, 40., 20.5), (17, 40., 21.)];
    let mut engine = behind_the_shell(&bots);
    let stopped = run(&mut engine, 1000, 9000, |engine| is_blocked(engine, FIRST)).unwrap();
    let (closed, _) = plans(&mut engine, stopped + 50, stopped + 6000, |engine| {
        !records(engine, "bot_crew_exit_closed").is_empty()
    });
    let closed = closed.expect("closed before six seconds are over");
    // It sets out for the other one a second later.
    let (_, tried) = plans(&mut engine, closed + 50, closed + 1500, |_| false);
    assert_eq!(tried, [closed + 1000]);
    let done = run(&mut engine, closed + 1550, 20_000, |engine| {
        gunner(engine, 5).is_some()
    });
    let done = done.expect("boards at the open exit");
    let bot = gunner(&engine, 5).unwrap();
    let rows = records(&engine, "bot_crew_exit_closed");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&rows[0]["exit"], &rows[0]["next"]),
        (&json!(position(SHUT)), &json!(position(OPEN)))
    );
    assert_eq!(
        (&rows[0]["object_index"], &rows[0]["bunker_index"]),
        (&json!(bot), &json!(5))
    );
    assert!(records(&engine, "bot_crew_released").is_empty());
    // The next bot goes there directly.
    let goals = |engine: &World| -> Vec<serde_json::Value> {
        let rows = records(engine, "bot_crew_assigned");
        rows.iter().map(|row| row["goal"].clone()).collect()
    };
    engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
    let (taken, tried) = plans(&mut engine, done + 50, done + 30_000, |engine| {
        gunner(engine, 5).is_some_and(|next| next != bot)
    });
    assert!(taken.is_some());
    assert_eq!(tried.len(), 1, "its way was planned once");
    assert_eq!(
        goals(&engine),
        [json!(position(SHUT)), json!(position(OPEN))]
    );
    assert_eq!(records(&engine, "bot_crew_exit_closed").len(), 1);
    // Whoever has the gun, the exit stays closed.
    let generation = bot_life(&engine, bot);
    engine.bot_crews.man(GUN, Crew { bot, generation });
    assert_eq!(post(&engine, 5).closed, [position(SHUT)]);
    // A rebuilt bunker has all its exits again.
    let mut engine = behind_the_shell(&bots);
    engine.build_posts();
    engine.bot_crews.posts[0].closed = vec![position(SHUT)];
    destroy(&mut engine, 5);
    tick(&mut engine, 1000);
    rebuild_hospital(&mut engine, 5);
    tick(&mut engine, 1250);
    assert_eq!(goals(&engine), [json!(position(SHUT))]);
}

#[test]
fn an_exit_is_closed_only_by_two_stops_in_one_place_with_nobody_in_the_way() {
    // Another bot stands where it is stopped.
    let mut engine = behind_the_shell(&[(16, 40., 20.5), (0, 26.4, 21.4)]);
    engine.bot_registry.bots.get_mut(&21).unwrap().dev_held = true;
    run(&mut engine, 1000, 20_000, |_| false);
    assert_eq!(walker(&engine, 5), Some(FIRST));
    assert!(records(&engine, "bot_crew_exit_closed").is_empty());
    // One stop is not enough.
    let mut engine = behind_the_shell(&[(16, 40., 20.5)]);
    let blocked = run(&mut engine, 1000, 9000, |engine| is_blocked(engine, FIRST)).unwrap();
    run(&mut engine, blocked + 50, blocked + 50, |_| false);
    assert!(post(&engine, 5).way.stopped_at.is_some());
    assert!(records(&engine, "bot_crew_exit_closed").is_empty());
    // It was stopped before, but somewhere else.
    let mut engine = behind_the_shell(&[(16, 40., 20.5)]);
    tick(&mut engine, 1000);
    let blocked = run(&mut engine, 1050, 9000, |engine| is_blocked(engine, FIRST)).unwrap();
    engine.bot_crews.posts[0].way.stopped_at = Some((position([28., 0., 20.]), at(0)));
    run(&mut engine, blocked + 50, blocked + 50, |_| false);
    assert!(records(&engine, "bot_crew_exit_closed").is_empty());
    // The next stop comes less than two seconds after this one. The one after
    // that counts, before six seconds are over.
    let first = blocked + 50;
    let closed = |engine: &World| {
        if let Some((_, since)) = post(engine, 5).way.stopped_at {
            assert_eq!(since, at(first));
        }
        !records(engine, "bot_crew_exit_closed").is_empty()
    };
    let (when, tried) = plans(&mut engine, blocked + 100, blocked + 9000, closed);
    assert_eq!(tried.len(), 2, "{tried:?}");
    assert!((2000..6000).contains(&(when.unwrap() - first)), "{when:?}");
    assert!(records(&engine, "bot_crew_released").is_empty());
}

#[test]
fn a_gun_with_no_exit_left_rests_for_a_minute_and_then_has_them_all_again() {
    let mut engine = behind_the_shell(&[(16, 40., 20.5), (17, 40., 21.)]);
    // The other exit is walled off as well.
    obstruct(&mut engine, &[[25.7, 19., 26., 22.], [25., 33., 31., 33.3]]);
    let times = |engine: &World, op: &str| -> Vec<u64> {
        let rows = records(engine, op);
        rows.iter()
            .map(|row| row["timestamp_ms"].as_u64().unwrap())
            .collect()
    };
    let resting = run(&mut engine, 1000, 60_000, |engine| {
        !times(engine, "bot_crew_unreachable").is_empty()
    });
    let resting = resting.expect("rests");
    let rows = records(&engine, "bot_crew_exit_closed");
    let next: Vec<_> = rows.iter().map(|row| row["next"].clone()).collect();
    assert_eq!(next, [json!(position(OPEN)), json!(null)]);
    let row = &records(&engine, "bot_crew_unreachable")[0];
    assert_eq!(
        (&row["bunker_index"], &row["reason"], &row["rest_ms"]),
        (&json!(5), &json!("exits_closed"), &json!(60_000))
    );
    let released = crew_rows(&engine, "bot_crew_released");
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].2, "exits_closed");
    // Nobody has failed, and nobody is sent or said to be missing meanwhile.
    let post_5 = post(&engine, 5).clone();
    assert!(post_5.unfit.is_empty() && post_5.failures.is_empty() && post_5.closed.is_empty());
    assert_eq!(open_from(&engine), at(resting + 60_000));
    let written = |engine: &World| {
        [
            "bot_crew_assigned",
            "bot_crew_exit_closed",
            "bot_crew_unreachable",
        ]
        .map(|op| times(engine, op).len())
    };
    run(&mut engine, resting + 50, resting + 59_950, |_| false);
    assert_eq!(written(&engine), [1, 2, 1]);
    // One try a minute, as long as it stays like that.
    run(&mut engine, resting + 60_000, resting + 200_000, |_| false);
    let unreachable = times(&engine, "bot_crew_unreachable");
    assert!(unreachable.len() >= 2, "{unreachable:?}");
    assert!(unreachable.windows(2).all(|two| two[1] - two[0] >= 60_000));
    let [sent, closed, said] = written(&engine);
    assert!(
        sent <= said + 1 && closed <= 2 * sent,
        "{sent} {closed} {said}"
    );
    // Once an exit is free a bot boards, one that was stopped here too.
    obstruct(&mut engine, &[]);
    let done = run(
        &mut engine,
        resting + 200_050,
        resting + 290_000,
        |engine| gunner(engine, 5).is_some(),
    );
    assert!(done.is_some());
}

#[test]
fn a_gun_does_not_rest_while_another_floor_has_an_open_exit() {
    // [`behind_the_shell`] on two floors: three bots on the one with the exit
    // nobody can board from, and farther off one on that of the open exit.
    let bots = [
        (16, 40., 20.5),
        (17, 40., 21.),
        (18, 40., 21.5),
        (19, 58., 58.),
    ];
    let floors = [[1., 1., 59., 30.], [1., 32., 59., 59.]];
    let mut engine = staffed_on(2, &bots, &floors);
    destroy(&mut engine, 6);
    place_hospital(&mut engine, 5, [20., 9., 20.]);
    place_exit(&mut engine, 5, [20., 0., 20.]);
    let exits = [SHUT, OPEN].map(|[x, y, z]| [x - 20., y, z - 20.]);
    place_exits(&mut engine, 5, &exits);
    obstruct(&mut engine, &[[25.7, 19., 26., 22.]]);
    let done = run(&mut engine, 1000, 60_000, |engine| {
        gunner(engine, 5).is_some()
    });
    let sent = crew_rows(&engine, "bot_crew_assigned");
    assert!(done.is_some(), "{sent:?}");
    assert_eq!(gunner(&engine, 5), Some(FIRST + 3));
    // One of the three has found that out for all of them.
    let sent: Vec<_> = sent.iter().map(|row| row.1).collect();
    assert_eq!(sent, [FIRST, FIRST + 3]);
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, FIRST, "exits_closed".to_owned())]
    );
    assert!(records(&engine, "bot_crew_unreachable").is_empty());
    let post = post(&engine, 5);
    assert!(post.unfit.is_empty() && post.failures.is_empty());
}

#[test]
fn closed_exits_open_again_when_no_other_is_left_on_a_bots_floor() {
    let mut engine = behind_the_shell(&[(16, 40., 20.5)]);
    engine.build_posts();
    engine.bot_crews.posts[0].closed = [SHUT, OPEN].map(position).to_vec();
    ticks(&mut engine, 1000, 11_050);
    let (reason, when, ..) = &empty(&engine)[0];
    assert_eq!((&reason[..], *when), ("exits_closed", 11_000));
    assert!(post(&engine, 5).closed.is_empty());
    ticks(&mut engine, 11_050, 11_300);
    assert_eq!(walker(&engine, 5), Some(FIRST));
}

#[test]
fn a_bot_passes_over_an_exit_it_finds_no_way_to() {
    // The way on along the first corridor of the `MAZE` is blocked. Of the
    // other two exits the nearer one is 130 m to walk, the other one behind.
    let mut engine = three_exits(&[(16, 25., 50.)]);
    let closed = run(&mut engine, 1000, 20_000, |engine| {
        !records(engine, "bot_crew_exit_closed").is_empty()
    });
    let closed = closed.unwrap();
    // It looks for a way to each of the others after a second.
    let (_, tried) = plans(&mut engine, closed + 50, closed + 2500, |_| false);
    assert_eq!(tried, [closed + 2000]);
    let done = run(&mut engine, closed + 2550, 30_000, |engine| {
        gunner(engine, 5).is_some()
    });
    assert!(done.is_some());
    let rows = records(&engine, "bot_crew_exit_closed");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["next"], json!(position(FAR)));
}

#[test]
fn a_bot_that_cannot_move_lets_the_others_try() {
    // The nearest bot is walled in, 8 m from the only exit. The other one has
    // 29 m to walk.
    let mut engine = staffed(2, &[(16, 30., 20.), (17, 22., 49.)]);
    destroy(&mut engine, 6);
    let walls = [
        [28.8, 18.8, 29., 21.2],
        [31., 18.8, 31.2, 21.2],
        [28.8, 18.8, 31.2, 19.],
        [28.8, 21., 31.2, 21.2],
    ];
    obstruct(&mut engine, &walls);
    let sent = |engine: &World| -> Vec<u16> {
        let rows = crew_rows(engine, "bot_crew_assigned");
        rows.into_iter().map(|(_, bot, _)| bot).collect()
    };
    let done = run(&mut engine, 1000, 90_000, |engine| {
        gunner(engine, 5).is_some()
    });
    assert_eq!(gunner(&engine, 5), Some(FIRST + 1), "{:?}", sent(&engine));
    assert_eq!(sent(&engine), [FIRST, FIRST + 1]);
    // It has not failed: once the others are gone it has another turn.
    assert!(post(&engine, 5).unfit.is_empty());
    let other = engine.bot_registry.bots.get_mut(&(FIRST + 1)).unwrap();
    other.health = 0;
    let from = done.unwrap() + 50;
    run(&mut engine, from, from + 15_000, |engine| {
        walker(engine, 5).is_some()
    });
    assert_eq!(walker(&engine, 5), Some(FIRST));
}

#[test]
fn a_bot_called_away_goes_behind_the_others_but_not_for_a_player() {
    for by_a_player in [true, false] {
        let mut engine = staffed(2, &[(16, 25., 20.), (17, 40., 20.)]);
        destroy(&mut engine, 6);
        tick(&mut engine, 1000);
        assert_eq!(walker(&engine, 5), Some(FIRST));
        let hold = |engine: &mut World, held| {
            engine.bot_registry.bots.get_mut(&FIRST).unwrap().dev_held = held;
        };
        if by_a_player {
            board(&mut engine, 5, 3, 1010);
        } else {
            hold(&mut engine, true);
        }
        tick(&mut engine, 1050);
        assert_eq!(walker(&engine, 5), None);
        if by_a_player {
            leave(&mut engine, 1060);
            walk_to(&mut engine, [55., 0., 5.]);
        }
        hold(&mut engine, false);
        assert!(at_work(&engine, FIRST));
        ticks(&mut engine, 1100, 1300);
        let next = if by_a_player { FIRST } else { FIRST + 1 };
        assert_eq!(walker(&engine, 5), Some(next));
    }
}

/// The [`MAZE`] with `bots`, and a gun out of reach from the ground with three
/// exits: `NEAR` behind a wall in the first corridor, 130 m to walk from there
/// to the next one, and `BEHIND` where the corridor began.
fn three_exits(bots: &[(u16, f32, f32)]) -> World {
    let mut engine = staffed_on(2, bots, MAZE);
    destroy(&mut engine, 6);
    place_hospital(&mut engine, 5, [20., 9., 20.]);
    place_exit(&mut engine, 5, [20., 0., 20.]);
    let exits = [NEAR, FAR, BEHIND].map(|[x, y, z]| [x - 20., y, z - 20.]);
    place_exits(&mut engine, 5, &exits);
    obstruct(&mut engine, &[[30., 46., 30.3, 54.]]);
    engine
}
const NEAR: [f32; 3] = [35., 0., 50.];
const FAR: [f32; 3] = [40., 0., 30.];
const BEHIND: [f32; 3] = [3., 0., 50.];

#[test]
fn closed_exits_open_again_when_the_others_are_too_far_to_walk() {
    // The first gunner dies at the gun, or as soon as it has closed an exit.
    for at_the_gun in [true, false] {
        let mut engine = three_exits(&[(16, 25., 50.), (17, 20., 50.)]);
        let hold = |engine: &mut World, bot, held| {
            engine.bot_registry.bots.get_mut(&bot).unwrap().dev_held = held;
        };
        hold(&mut engine, FIRST + 1, true);
        let gone = run(&mut engine, 1000, 40_000, |engine| {
            gunner(engine, 5).is_some()
                || !at_the_gun && !records(engine, "bot_crew_exit_closed").is_empty()
        });
        let gone = gone.unwrap();
        assert_eq!(post(&engine, 5).closed, [position(NEAR)]);
        engine.bot_registry.bots.get_mut(&FIRST).unwrap().health = 0;
        // Of the exits still open the nearest to the next one is the far one.
        put(&mut engine, FIRST + 1, [28., 0.005, 50.]);
        hold(&mut engine, FIRST + 1, false);
        let next = (gone + 50..gone + 60_000).step_by(50).find(|&ms| {
            // The first one has no part in this in its next life.
            hold(&mut engine, FIRST, true);
            run(&mut engine, ms, ms, |_| false);
            gunner(&engine, 5) == Some(FIRST + 1)
        });
        let told = records(&engine, "bot_crew_unreachable");
        assert!(next.is_some(), "{at_the_gun}: {told:?}");
        assert_eq!(empty(&engine)[0].0, "route_too_long");
        assert_eq!(crew_rows(&engine, "bot_crew_assigned").len(), 2);
    }
}

#[test]
fn a_walk_stopped_where_there_is_no_floor_leaves_the_open_exits_to_others() {
    // [`behind_the_shell`], where the floor ends beside the walker's way.
    let bots = [(16, 40., 20.5), (17, 50., 30.)];
    let mut engine = staffed_on(2, &bots, &[[1., 19.3, 59., 59.]]);
    destroy(&mut engine, 6);
    place_hospital(&mut engine, 5, [20., 9., 20.]);
    place_exit(&mut engine, 5, [20., 0., 20.]);
    let exits = [SHUT, OPEN].map(|[x, y, z]| [x - 20., y, z - 20.]);
    place_exits(&mut engine, 5, &exits);
    obstruct(&mut engine, &[[25.7, 17., 26., 22.]]);
    let blocked = run(&mut engine, 1000, 9000, |engine| is_blocked(engine, FIRST)).unwrap();
    run(&mut engine, blocked + 50, blocked + 2050, |_| false);
    let again = run(&mut engine, blocked + 2100, blocked + 6000, |engine| {
        follows_route(engine, FIRST)
    });
    // It is pushed off the floor before it stops for good.
    let here = engine.bot_registry.bots[&FIRST]
        .target
        .runtime
        .unwrap()
        .position;
    let off = [here.x, here.y, here.z - 0.9];
    let mesh = engine.navmesh_world.clone().unwrap();
    assert!(mesh.component_id(point(here)).is_ok());
    assert!(mesh.component_id(off.map(f64::from)).is_err(), "{off:?}");
    stand_walker(&mut engine, FIRST, off);
    let from = again.unwrap() + 50;
    let done = run(&mut engine, from, from + 30_000, |engine| {
        gunner(engine, 5).is_some()
    });
    let rows = records(&engine, "bot_crew_exit_closed");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["next"], json!(position(OPEN)));
    let stopped: replication::CharacterPosition =
        serde_json::from_value(rows[0]["position"].clone()).unwrap();
    assert!(mesh.component_id(point(stopped)).is_err(), "{stopped:?}");
    // It cannot walk from there itself, but has not failed. The next one goes
    // to the open exit at once, and the gun does not rest.
    assert!(done.is_some());
    assert_eq!(gunner(&engine, 5), Some(FIRST + 1));
    assert_eq!(
        crew_rows(&engine, "bot_crew_released"),
        [(5, FIRST, "off_navmesh".to_owned())]
    );
    assert_eq!(
        records(&engine, "bot_crew_assigned")[1]["goal"],
        json!(position(OPEN))
    );
    assert!(records(&engine, "bot_crew_unreachable").is_empty());
    assert!(post(&engine, 5).unfit.is_empty());
}

/// [`run`], checking that no tick plans more than two routes. Returns the
/// most any did.
fn most_routes(engine: &mut World, from: u64, to: u64, mut then: impl FnMut(&mut World)) -> usize {
    let mut most = 0;
    for ms in (from..=to).step_by(50) {
        let before = engine.bot_crews.clone();
        run(engine, ms, ms, |_| false);
        let ways = before.posts.iter().zip(&engine.bot_crews.posts);
        let ways = ways.filter(|(before, post)| {
            let (before, way) = (&before.way, &post.way);
            way.set_out == at(ms) && before.set_out != way.set_out
                || way.set_out == before.set_out
                    && (way.replans > before.replans || way.no_route.len() > before.no_route.len())
        });
        let known = engine.bot_crews.unroutable.values();
        let in_vain = known
            .flat_map(|known| known.hospitals.values())
            .filter(|way| way.planned_at == at(ms) && way.reason == "route_too_long");
        let routes = ways.count() + in_vain.count();
        assert!(routes <= 2, "{routes} at {ms}");
        most = most.max(routes);
        then(engine);
    }
    most
}

#[test]
fn guns_no_bot_gets_to_cost_little() {
    let written = |engine: &World| {
        let text = String::from_utf8(engine.writer.clone()).unwrap();
        text.lines()
            .filter(|row| row.contains("\"bot_crew_"))
            .count()
    };
    // The only way to both guns is walled off. For most bots it is too long.
    let others = [
        (16, 57., 30.),
        (16, 57., 29.),
        (17, 57., 28.),
        (18, 57., 27.),
    ];
    let mut engine = hopeless(12, &others);
    obstruct(&mut engine, &[[30., 16., 31., 24.]]);
    assert_eq!(most_routes(&mut engine, 1000, 301_000, |_| ()), 2);
    // Every walk ends, and after each few of them the gun rests for a minute.
    let rows = written(&engine);
    assert!((10..=60).contains(&rows), "{rows}");
    // The bot is called away as soon as it has closed an exit, so that none is
    // ever the last one: ten seconds later the exit is open again.
    let mut engine = three_exits(&[(16, 28., 50.)]);
    let mut closed = 0;
    most_routes(&mut engine, 1000, 121_000, |engine| {
        let closed_now = records(engine, "bot_crew_exit_closed").len();
        let bot = engine.bot_registry.bots.get_mut(&FIRST).unwrap();
        bot.dev_held = closed_now > closed;
        closed = closed_now;
    });
    assert!((5..=12).contains(&closed), "{closed}");
    let rows = written(&engine);
    assert!(rows <= 4 * closed + 4, "{closed}: {rows}");
}
