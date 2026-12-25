//! SYNTHETIC checks of the final death stage and the weapon request. Invented
//! players, kits, positions and timings; no game files.
use super::*;
use crate::bot_incapacitation::tests::{self as bots, shooting_range};
use crate::death_wire_tests::{at, blast, claimed, kill_self};
use crate::human_kill_reward_tests::native_hit;
use crate::seated_death::tests::{Terminal, decode};
use crate::spawn_progression::{ready, reserve};

const PROMPT: Option<&str> = Some("prompt");
const SWAP: Option<&str> = Some("swap");
const FINAL: Option<[u8; 3]> = Some([3, 0, 0]);
const UNMARKED: Option<[u8; 3]> = Some([0; 3]);

pub(crate) fn setting(value: Option<&str>) -> WeaponScavenge {
    WeaponScavenge::parse(value).unwrap()
}
pub(crate) fn name(player: u16) -> String {
    format!("synthetic-reservation-{player:04}")
}
pub(crate) fn actor(engine: &Engine<Vec<u8>>, player: u16) -> &Active {
    engine.reservation_actor(&name(player)).unwrap()
}
pub(crate) fn actor_mut(engine: &mut Engine<Vec<u8>>, player: u16) -> &mut Active {
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.player == player)
        .unwrap()
}
pub(crate) fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["op"] == op)
        .collect()
}

/// Player 0 (30 HP) is the victim, 1 its armed enemy and 2 looks on.
pub(crate) fn humans(value: Option<&str>) -> Engine<Vec<u8>> {
    let mut engine = crate::human_kill_reward_tests::fixture();
    reserve(&mut engine, 2);
    let onlooker = engine.active.as_mut().unwrap();
    ready(onlooker);
    onlooker.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    for player in 0..3 {
        actor_mut(&mut engine, player).pending_shared.clear();
    }
    engine.weapon_scavenge = setting(value);
    engine
}
pub(crate) fn request(player: u16, payload: &[u8]) -> Request {
    Request::Event {
        v: BRIDGE_VERSION,
        request_id: "synthetic-scavenge-event".into(),
        reservation_id: name(player),
        world_id: 1,
        player_id: player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(payload),
    }
}
/// One engine-side event, relayed to the peers as the engine does.
pub(crate) fn event(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    payload: &[u8],
    ms: u64,
) -> Response {
    let response = engine.handle(request(player, payload), at(ms), 1);
    assert!(response.ok, "{:?}", response.error);
    response
}
/// Every update `player` was sent or still has queued.
fn wires(engine: &Engine<Vec<u8>>, sent: &[OutboundMessage], player: u16) -> Vec<Vec<u8>> {
    sent.iter()
        .filter(|m| m.player_id == player)
        .map(|m| protocol::decode_hex(&m.payload_hex))
        .chain(actor(engine, player).pending_shared.iter().cloned())
        .collect()
}
/// Character `character`'s health updates at 0 HP, as (state 7's user data).
fn deaths(engine: &Engine<Vec<u8>>, wires: &[Vec<u8>], character: u16) -> Vec<Option<[u8; 3]>> {
    wires
        .iter()
        .filter_map(|wire| decode(wire, engine.wire_profile))
        .filter(|t: &Terminal| t.character == character && t.health == Some(0))
        .map(|t| {
            t.state.map(|state| {
                assert_eq!((state.state, state.stance), (7, 0));
                state.user_data
            })
        })
        .collect()
}
fn seen(engine: &Engine<Vec<u8>>, sent: &[OutboundMessage]) -> [Vec<Option<[u8; 3]>>; 3] {
    [0, 1, 2].map(|player| deaths(engine, &wires(engine, sent, player), 0))
}
/// The owner's report of state 7 at death stage 3: it gives up.
fn give_up(engine: &Engine<Vec<u8>>, player: u16, ms: u64) -> Vec<u8> {
    replication::multiplayer::CharacterOwnerDelta {
        sequence: actor(engine, player).latest_owner_sequence + 1,
        timestamp_ms: ms as u32,
        player,
        fields: &player_tracking::ClientCharacterFields {
            state: Some(replication::CharacterState {
                state: 7,
                stance: 0,
                user_data: [3, 2, 0],
            }),
            ..Default::default()
        },
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap()
}

/// How a human dies here; each returns what everybody was sent.
#[derive(Clone, Copy, Debug)]
enum End {
    Bullet,
    KillSelf,
    GiveUp,
    Expiry,
    Blast,
}
const ENDS: [End; 5] = [
    End::Bullet,
    End::KillSelf,
    End::GiveUp,
    End::Expiry,
    End::Blast,
];
pub(crate) fn down(engine: &mut Engine<Vec<u8>>) -> Vec<OutboundMessage> {
    let sent = event(engine, 1, &native_hit(0x0380_0000, 17), 1000).messages;
    assert!(matches!(
        actor(engine, 0).life,
        CharacterLife::Incapacitated { .. }
    ));
    sent
}
fn end(engine: &mut Engine<Vec<u8>>, end: End) -> Vec<OutboundMessage> {
    if matches!(end, End::GiveUp | End::Expiry) {
        down(engine);
        for player in 0..3 {
            actor_mut(engine, player).pending_shared.clear();
        }
    }
    let sent = match end {
        End::Bullet => {
            engine.incapacitation_rules = None;
            event(engine, 1, &native_hit(0x0380_0000, 17), 1000).messages
        }
        End::KillSelf => event(engine, 0, &kill_self(0), 1000).messages,
        End::GiveUp => {
            let wire = give_up(engine, 0, 1500);
            event(engine, 0, &wire, 1500).messages
        }
        End::Expiry => {
            engine.tick_incapacitation(at(8000), 1).unwrap();
            Vec::new()
        }
        End::Blast => {
            blast(engine, 0x0380_0000, 4);
            Vec::new()
        }
    };
    assert!(
        matches!(actor(engine, 0).life, CharacterLife::AwaitingRespawn { .. }),
        "{end:?}"
    );
    sent
}
#[test]
fn the_setting_is_off_prompt_or_swap_and_anything_else_refuses_startup() {
    assert_eq!(ENV, "MAG_GAMEPLAY_WEAPON_SCAVENGE");
    assert_eq!(WeaponScavenge::default(), WeaponScavenge::Off);
    for off in [None, Some(""), Some(" "), Some("0")] {
        assert_eq!(WeaponScavenge::parse(off), Ok(WeaponScavenge::Off));
    }
    assert_eq!(WeaponScavenge::parse(PROMPT), Ok(WeaponScavenge::Prompt));
    assert_eq!(WeaponScavenge::parse(SWAP), Ok(WeaponScavenge::Swap));
    for bad in ["1", "on", "Prompt", "Swap", "give"] {
        assert_eq!(
            WeaponScavenge::parse(Some(bad)),
            Err("invalid_weapon_scavenge")
        );
    }
}

#[test]
fn peers_learn_that_a_human_is_finally_dead_and_its_own_client_does_not() {
    for (how, value) in ENDS
        .into_iter()
        .flat_map(|how| [(how, PROMPT), (how, SWAP)])
    {
        let mut engine = humans(value);
        let sent = end(&mut engine, how);
        let [own, killer, onlooker] = seen(&engine, &sent);
        // At expiry the own client gets the health field alone, as before.
        let unmarked = if matches!(how, End::Expiry) {
            None
        } else {
            UNMARKED
        };
        assert_eq!(own, [unmarked], "{how:?}");
        assert_eq!(killer, [FINAL], "{how:?}");
        assert_eq!(onlooker, [FINAL], "{how:?}");
    }
}

/// That off sends what a world always sent is pinned in `death_wire_tests`.
#[test]
fn owners_never_see_a_difference_and_peers_get_updates_of_the_same_size() {
    for how in ENDS {
        let run = |value| {
            let mut engine = humans(value);
            let sent = end(&mut engine, how);
            [0, 1, 2].map(|player| wires(&engine, &sent, player))
        };
        let off = run(None);
        assert_eq!(off, run(Some("0")), "{how:?}");
        let prompt = run(PROMPT);
        assert_eq!(off[0], prompt[0], "{how:?}: the owner's packets");
        assert_ne!(off[1], prompt[1], "{how:?}: a peer's packets");
        assert_eq!(off[1].len(), prompt[1].len(), "{how:?}");
    }
}

#[test]
fn a_downed_human_is_not_marked() {
    let mut engine = humans(PROMPT);
    let sent = down(&mut engine);
    assert_eq!(
        seen(&engine, &sent),
        [vec![UNMARKED], vec![UNMARKED], vec![UNMARKED]]
    );
}

#[test]
fn a_death_that_waits_behind_queued_updates_keeps_both_forms() {
    let mut engine = humans(PROMPT);
    let filler = replication::multiplayer::CharacterRemoval {
        sequence: 1,
        timestamp_ms: 1,
        player: 9,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    let victim = actor_mut(&mut engine, 0);
    victim.ordered_health_pending = true;
    victim.pending_shared.push_back(filler);
    let sent = event(&mut engine, 0, &kill_self(0), 1000).messages;
    assert!(!records(&engine, "event").last().unwrap()["ordered_health"].is_null());
    assert_eq!(
        seen(&engine, &sent),
        [vec![UNMARKED], vec![FINAL], vec![FINAL]]
    );
}

/// The two snapshots differ in the two bits that make stage 0 into 3.
fn assert_marked(marked: &[u8], plain: &[u8]) {
    assert_eq!(marked.len(), plain.len());
    let bits: u32 = marked
        .iter()
        .zip(plain)
        .map(|(a, b)| (a ^ b).count_ones())
        .sum();
    assert_eq!(bits, 2);
}

#[test]
fn a_joining_client_learns_which_humans_are_finally_dead() {
    for (value, downed) in [(PROMPT, false), (PROMPT, true), (None, false)] {
        let mut engine = humans(value);
        actor_mut(&mut engine, 0).spawn_delta = Some(Vec::new());
        down(&mut engine);
        if !downed {
            engine.tick_incapacitation(at(8000), 1).unwrap();
        }
        reserve(&mut engine, 3);
        for player in 0..4 {
            actor_mut(&mut engine, player).claimed = Some(claimed(player));
        }
        let sent = event(&mut engine, 3, &[0, 6, 0x80], 8100).messages;
        assert!(actor(&engine, 3).initial_objects.is_some());
        let dead = actor(&engine, 0);
        let marked = dead.snapshot(at(8100), true).unwrap();
        let plain = dead.snapshot(at(8100), false).unwrap();
        let expected = if value == PROMPT { &marked } else { &plain };
        if downed {
            assert_eq!(marked, plain, "a downed human has no stage of its own");
        } else {
            assert_marked(&marked, &plain);
        }
        // Everything after the header's sequence numbers.
        assert!(
            wires(&engine, &sent, 3)
                .iter()
                .any(|wire| wire.get(10..) == Some(&expected[10..])),
            "{value:?} {downed}"
        );
    }
}

/// The bot updates queued for the human, who holds the bot's snapshot.
fn range(value: Option<&str>) -> (Engine<Vec<u8>>, u16) {
    let (mut engine, target) = shooting_range();
    engine.weapon_scavenge = setting(value);
    let id = engine.active.as_ref().unwrap().reservation.id.clone();
    engine.bot_registry.known_for_test(&id).insert(target);
    ready(engine.active.as_mut().unwrap());
    engine.active.as_mut().unwrap().pending_shared.clear();
    (engine, target)
}
fn last_death(engine: &Engine<Vec<u8>>, target: u16) -> Option<[u8; 3]> {
    let active = engine.active.as_ref().unwrap();
    let all: Vec<_> = active
        .replication_history
        .iter()
        .chain(&active.pending_shared)
        .cloned()
        .collect();
    *deaths(engine, &all, target).last().unwrap()
}

#[test]
fn a_bot_is_marked_once_no_medic_can_help_it() {
    for (value, stage) in [(PROMPT, FINAL), (None, UNMARKED)] {
        // Killed outright by a grenade.
        let (mut engine, target) = range(value);
        bots::queue_grenade(&mut engine, target, 40., true);
        bots::owner_update(&mut engine, 1000);
        assert_eq!(last_death(&engine, target), stage);

        // Downed, then finished.
        let (mut engine, target) = range(value);
        bots::shoot(&mut engine, target, 1000);
        assert_eq!(last_death(&engine, target), UNMARKED, "downed");
        bots::shoot(&mut engine, target, 1100);
        assert_eq!(last_death(&engine, target), UNMARKED, "still downed");
        bots::queue_grenade(&mut engine, target, 90., true);
        bots::owner_update(&mut engine, 1200);
        assert_eq!(last_death(&engine, target), stage, "finished");

        // Blown up, and killed by damage from outside a plan.
        let (mut engine, target) = range(value);
        let generation = bots::generation(&engine, target);
        blast(&mut engine, 0x0380_0000 | u32::from(target), generation);
        assert_eq!(last_death(&engine, target), stage, "blast");
        let (mut engine, target) = range(value);
        let damage = replication::CharacterDamage {
            health_quarter_points: 0,
            ..engine.bot_registry.bots[&target].damage
        };
        engine
            .apply_bot_damage(target, generation, damage, at(1000))
            .unwrap();
        assert_eq!(last_death(&engine, target), stage, "external");
    }
}

#[test]
fn the_end_of_a_bots_downed_time_carries_the_stage_with_its_health() {
    for (value, state) in [(PROMPT, FINAL), (None, None)] {
        let (mut engine, target) = range(value);
        bots::shoot(&mut engine, target, 1000);
        engine.active.as_mut().unwrap().pending_shared.clear();
        engine
            .bleed_out_bot(target, "no_medic_in_range", at(5000), 1)
            .unwrap();
        let queued: Vec<_> = engine
            .active
            .as_ref()
            .unwrap()
            .pending_shared
            .iter()
            .cloned()
            .collect();
        assert_eq!(queued.len(), 1, "one update");
        assert_eq!(deaths(&engine, &queued, target), [state]);
        assert!(finally_dead(&engine.bot_registry.bots[&target].damage));
    }
}

#[test]
fn a_bot_that_falls_to_its_death_is_marked() {
    for (value, stage) in [(PROMPT, FINAL), (None, UNMARKED)] {
        let mut engine = crate::bot_registry::identity_tests::populated_engine("Synthetic Fall")
            .with_fall_damage_rules(fall_damage::Rules {
                schema_version: 1,
                source_build: "retail".into(),
                application_id: 20231,
                min_height: 1.,
                damage_factor: 100.,
                minimum_damage_exclusive: 1.,
                jump_fall_state: 11,
                damage_type: 5,
                damage_source_type: 1,
            });
        engine.weapon_scavenge = setting(value);
        let id = *engine.bot_registry.bots.keys().next().unwrap();
        let runtime = engine
            .bot_registry
            .bots
            .get_mut(&id)
            .unwrap()
            .target
            .runtime
            .as_mut()
            .unwrap();
        let mut motion = bot_physics::Motion::new([2., 7., 2.]);
        motion.grounded = false;
        runtime.position.y = 7.;
        runtime.physics_motion = Some(motion);
        runtime.phase = development_target::BotPhase::Complete;
        reserve_onlooker(&mut engine);
        let mut found = Vec::new();
        for ms in (250..5000).step_by(250) {
            engine.tick_bots(at(ms), 1).unwrap();
            let queue = &mut engine.active.as_mut().unwrap().pending_shared;
            let queued: Vec<_> = std::mem::take(queue).into_iter().collect();
            found.extend(deaths(&engine, &queued, id));
        }
        assert_eq!(engine.bot_registry.bots[&id].health, 0);
        assert_eq!(found, [stage]);
    }
}
/// A ready human in a world of bots, far from both.
fn reserve_onlooker(engine: &mut Engine<Vec<u8>>) {
    let response = engine.handle(
        Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: "synthetic-onlooker".into(),
            reservation_id: name(0),
            world_id: 1,
            player_id: 0,
            account_id: 1,
            session_key: "aaaaaaaaaaaaaaaa".into(),
            access_key: "bbbbbbbbbbbbbbbb".into(),
            character: serde_json::from_value(json!({"name":"Synthetic Onlooker","faction":2,
                "head":0,"voice":0,"universe_id":26,"character_id":7}))
            .unwrap(),
        },
        Duration::ZERO,
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    ready(engine.active.as_mut().unwrap());
    let known: Vec<_> = engine.bot_registry.bots.keys().copied().collect();
    engine.bot_registry.known_for_test(&name(0)).extend(known);
}

#[test]
fn a_revived_bot_leaves_the_death_state_and_a_joining_client_gets_each_bots_stage() {
    for value in [PROMPT, None] {
        let mark = value.is_some();
        let (mut engine, target) = range(value);
        let snapshot = |engine: &Engine<Vec<u8>>, mark| {
            engine.bot_registry.bots[&target]
                .snapshot(at(2000), engine.wire_profile, mark)
                .unwrap()
        };
        bots::shoot(&mut engine, target, 1000);
        assert_eq!(snapshot(&engine, true), snapshot(&engine, false), "downed");
        let bot = &engine.bot_registry.bots[&target];
        let (generation, damage) = (
            bot.target.runtime.unwrap().generation,
            replication::CharacterDamage {
                health_quarter_points: 160,
                conditions: 0,
                ..bot.damage
            },
        );
        let mut revived = {
            let (mut engine, target) = range(value);
            bots::shoot(&mut engine, target, 1000);
            engine
        };
        revived
            .commit_bot_revive(target, generation, damage, at(1500))
            .unwrap();
        let queue = &revived.active.as_ref().unwrap().pending_shared;
        let update = decode(queue.back().unwrap(), revived.wire_profile).unwrap();
        assert_eq!(update.health, Some(160));
        let state = update.state.unwrap();
        assert_eq!((state.state, state.user_data), (1, [0; 3]));
        assert_eq!(snapshot(&revived, true), snapshot(&revived, false));

        engine
            .bleed_out_bot(target, "no_medic_in_range", at(1900), 1)
            .unwrap();
        let expected = snapshot(&engine, mark);
        assert_marked(&snapshot(&engine, true), &snapshot(&engine, false));
        let id = engine.active.as_ref().unwrap().reservation.id.clone();
        engine.bot_registry.known_for_test(&id).clear();
        engine.active.as_mut().unwrap().pending_shared.clear();
        engine.tick_bots(at(2000), 1).unwrap();
        assert!(
            engine
                .active
                .as_ref()
                .unwrap()
                .pending_shared
                .contains(&expected),
            "{value:?}"
        );
    }
}

fn configured(value: Option<&str>) -> Engine<Vec<u8>> {
    let mut engine = crate::spawn_progression::engine().with_weapon_scavenge(setting(value));
    let response = engine.handle(
        Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "synthetic-scavenge-configure".into(),
            minimum_players: 1,
            minimum_players_per_team: [0; 2],
            maximum_players: 8,
            application_id: 20231,
        },
        Duration::ZERO,
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    engine
}

#[test]
fn the_match_record_names_the_setting_only_where_it_is_on() {
    for (value, described) in [
        (None, Value::Null),
        (PROMPT, json!("prompt")),
        (SWAP, json!("swap")),
    ] {
        let engine = configured(value);
        let row = &records(&engine, "match_configured")[0];
        assert_eq!(row["weapon_scavenge"], described);
        assert_eq!(row.get("weapon_scavenge").is_some(), value.is_some());
    }
}

#[test]
fn a_prototype_world_has_no_scavenging() {
    // Message and field numbers were read for retail v1.0 only.
    let mut engine = looting(SWAP);
    assert!(engine.marks_final_deaths());
    engine.wire_profile = wire_profile::WireProfile::prototype();
    assert!(!engine.marks_final_deaths());
    let asked = request(1, &[0x02, 0x1e, 0, 9]);
    assert_eq!(engine.weapon_scavenge_corpse(&asked), None);
}

/// A looter (player 1), a human corpse (0), an onlooker (2) and a dead enemy
/// bot (index 9) lying 3 m away and 4 m lower.
fn looting(value: Option<&str>) -> Engine<Vec<u8>> {
    let (range, id) = shooting_range();
    let mut bot = range.bot_registry.bots[&id].clone();
    let mut engine = humans(value);
    let kit = actor(&engine, 1).equipped_loadout().unwrap();
    bot.target.object_index = 9;
    bot.target.loadout = kit;
    bot.target.squad = replication::SquadAddress::from_index(0).unwrap();
    bot.health = 0;
    bot.damage.health_quarter_points = 0;
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.since = at(2000);
    runtime.physics_motion = None;
    runtime.position = replication::CharacterPosition {
        x: 103.,
        y: -1.,
        z: 100.,
    };
    engine.bot_registry.bots.insert(9, bot);
    engine
}
fn ask(engine: &mut Engine<Vec<u8>>, body: &[u8], ms: u64) -> Response {
    let mut payload = V1.request_message.to_be_bytes().to_vec();
    payload.extend(body);
    engine.handle(request(1, &payload), at(ms), 1)
}
/// Everything a request could plausibly touch.
fn state_of(engine: &Engine<Vec<u8>>) -> Vec<String> {
    let mut state: Vec<_> = [0, 1, 2]
        .map(|player| {
            let a = actor(engine, player);
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                a.life,
                a.last_damage,
                a.spawned_loadout,
                a.current_inventory_handle,
                a.observed_primary,
                a.pending_shared,
                a.outbound_sequence,
                a.last_event
            )
        })
        .into();
    let bot = &engine.bot_registry.bots[&9];
    state.push(format!(
        "{:?} {:?} {:?}",
        bot.health, bot.damage, bot.target.loadout
    ));
    state
}

#[test]
fn a_request_is_recorded_with_what_is_known_and_changes_nothing() {
    let mut engine = looting(PROMPT);
    let before = state_of(&engine);
    let mut expect = |body: &[u8], ms: u64, corpse: Value, distance: Value, height: Value| {
        let response = ask(&mut engine, body, ms);
        assert!(response.ok, "{:?}", response.error);
        assert!(response.messages.is_empty(), "no reply");
        let rows = records(&engine, "weapon_scavenge_requested");
        let row = rows.last().unwrap();
        assert_eq!(row["timestamp_ms"], ms);
        assert_eq!(row["reservation_id"], name(1));
        assert_eq!(row["player_id"], 1);
        assert_eq!(
            row["looter"],
            json!({"state":"alive","seated":false,"team":1,"primary_item":2})
        );
        assert_eq!(row["corpse_index"], u16::from_be_bytes([body[0], body[1]]));
        assert_eq!(row["corpse"], corpse);
        assert_eq!(row["distance_m"], distance);
        assert_eq!(row["height_difference_m"], height);
        assert_eq!(row["dropped_since_last_record"], 0);
    };
    let bot = json!({"kind":"bot","state":"dead","same_team":false,"dead_for_ms":1500,
        "primary_item":2});
    expect(&[0, 9], 3500, bot, json!(5.0), json!(-4.0));
    let human = json!({"kind":"human","state":"alive","same_team":false,"dead_for_ms":null,
        "primary_item":2});
    expect(&[0, 0], 4000, human, json!(0.0), json!(0.0));
    // Big-endian: 0x0900 is not Character 9.
    expect(&[9, 0], 4500, Value::Null, Value::Null, Value::Null);
    assert_eq!(state_of(&engine), before);
    assert_eq!(records(&engine, "weapon_scavenge_requested").len(), 3);
    assert!(records(&engine, "event").is_empty());
}

#[test]
fn a_request_names_downed_and_dead_humans() {
    let mut engine = looting(PROMPT);
    down(&mut engine);
    assert!(ask(&mut engine, &[0, 0], 1500).ok);
    engine.tick_incapacitation(at(8000), 1).unwrap();
    assert!(ask(&mut engine, &[0, 0], 8500).ok);
    let states: Vec<_> = records(&engine, "weapon_scavenge_requested")
        .iter()
        .map(|row| row["corpse"]["state"].clone())
        .collect();
    assert_eq!(states, ["downed", "dead"]);
}

#[test]
fn a_request_of_another_size_is_malformed_and_changes_nothing() {
    let mut engine = looting(PROMPT);
    for body in [&[][..], &[9], &[0, 9, 0], &[0, 0, 0, 9]] {
        let kits = |engine: &Engine<Vec<u8>>| {
            [0, 1, 2].map(|p| format!("{:?}", actor(engine, p).spawned_loadout))
        };
        let before = kits(&engine);
        let response = ask(&mut engine, body, 3000);
        assert!(response.ok, "{:?}", response.error);
        assert!(response.messages.is_empty());
        assert_eq!(
            records(&engine, "event").last().unwrap()["decoded"],
            json!({"type":"malformed","error":"invalid_weapon_scavenge_length"})
        );
        assert_eq!(kits(&engine), before);
    }
    assert!(records(&engine, "weapon_scavenge_requested").is_empty());
}

#[test]
fn a_flood_of_requests_leaves_one_record_per_half_second_and_player() {
    let mut engine = looting(PROMPT);
    for ms in (3000..4100).step_by(10) {
        assert!(ask(&mut engine, &[0, 9], ms).ok);
    }
    let rows = records(&engine, "weapon_scavenge_requested");
    let seen: Vec<_> = rows
        .iter()
        .map(|r| {
            (
                r["timestamp_ms"].as_u64().unwrap(),
                r["dropped_since_last_record"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(seen, [(3000, 0), (3500, 49), (4000, 49)]);
    // Another player has a limit of its own.
    let other = engine.handle(request(2, &[0x02, 0x1e, 0, 9]), at(4100), 1);
    assert!(other.ok);
    assert_eq!(records(&engine, "weapon_scavenge_requested").len(), 4);
}

#[test]
fn only_an_admitted_players_own_message_is_a_request() {
    let run = |value| {
        let mut engine = looting(value);
        let answers: Vec<_> = (0..5)
            .map(|case| {
                let mut request = request(1, &[0x02, 0x1e, 0, 9]);
                let Request::Event {
                    reservation_id,
                    player_id,
                    world_id,
                    plugin_id,
                    rt_type,
                    ..
                } = &mut request
                else {
                    unreachable!()
                };
                match case {
                    0 => *reservation_id = "synthetic-nobody".into(),
                    1 => *player_id = 2,
                    2 => *world_id = 2,
                    3 => *plugin_id = Some(2),
                    _ => *rt_type = 0x3e,
                }
                let response = engine.handle(request, at(3000), 1);
                assert!(response.messages.is_empty());
                (response.ok, response.error)
            })
            .collect();
        assert!(records(&engine, "weapon_scavenge_requested").is_empty());
        assert!(records(&engine, "weapon_scavenged").is_empty());
        answers
    };
    let off = run(None);
    assert_eq!(run(PROMPT), off, "handled as any unknown message");
    assert_eq!(run(SWAP), off);
}

#[test]
fn off_takes_the_request_for_an_unknown_message_as_before() {
    let mut engine = looting(None);
    for body in [&[0, 9][..], &[0, 9], &[9]] {
        let response = ask(&mut engine, body, 3000);
        assert!(response.ok && response.messages.is_empty());
        assert_eq!(
            records(&engine, "event").last().unwrap()["decoded"],
            json!({"type":"unknown","message_type":0x021e})
        );
    }
    assert!(records(&engine, "weapon_scavenge_requested").is_empty());
}
