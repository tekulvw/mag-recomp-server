//! SYNTHETIC record of every byte clients are sent around deaths, bodies and
//! new lives, and for a message the worker does not know. The digests were
//! taken from a worker without weapon scavenging (`weapon_scavenge`), so they
//! show that a world without that setting sends what it would without it.
//!
//! A change that is meant to alter these updates has to update the digests;
//! the failure prints the new ones. Invented players and positions only.
use super::*;
use crate::bot_incapacitation::tests as bots;
use crate::human_kill_reward_tests::native_hit;
use crate::spawn_progression::{ready, reserve, tests::reserve_faction};
use sha2::{Digest, Sha256};

pub(crate) fn at(ms: u64) -> Duration {
    Duration::from_millis(ms)
}
fn actors(engine: &mut Engine<Vec<u8>>) -> impl Iterator<Item = &mut Active> {
    engine.active.iter_mut().chain(engine.peers.values_mut())
}
fn actor(engine: &mut Engine<Vec<u8>>, player: u16) -> &mut Active {
    actors(engine)
        .find(|a| a.reservation.player == player)
        .unwrap()
}

/// Everything each player was sent, in order.
#[derive(Default)]
pub(crate) struct Transcript {
    hash: Sha256,
    pub(crate) packets: usize,
}
impl Transcript {
    pub(crate) fn add(&mut self, player: u16, packet: &[u8]) {
        self.hash.update(player.to_be_bytes());
        self.hash.update((packet.len() as u32).to_be_bytes());
        self.hash.update(packet);
        self.packets += 1;
    }
    fn response(&mut self, response: &Response) {
        assert!(response.ok, "{:?}", response.error);
        for message in &response.messages {
            self.add(
                message.player_id,
                &protocol::decode_hex(&message.payload_hex),
            );
        }
    }
    /// What waits in the players' queues now, and stays there.
    fn queues(&mut self, engine: &mut Engine<Vec<u8>>) {
        let mut queued: Vec<_> = actors(engine)
            .map(|a| (a.reservation.player, a.pending_shared.clone()))
            .collect();
        queued.sort_by_key(|(player, _)| *player);
        for (player, packets) in queued {
            for packet in &packets {
                self.add(player, packet);
            }
        }
    }
    /// The number of packets and the first eight bytes of their digest.
    pub(crate) fn finish(self) -> String {
        let digest = self.hash.finalize();
        format!("{}:{}", self.packets, protocol::encode_hex(&digest[..8]))
    }
}

fn event(engine: &mut Engine<Vec<u8>>, log: &mut Transcript, player: u16, wire: &[u8], ms: u64) {
    let reservation_id = actor(engine, player).reservation.id.clone();
    let response = engine.handle(
        Request::Event {
            v: BRIDGE_VERSION,
            request_id: "synthetic-death-wire".into(),
            reservation_id,
            world_id: 1,
            player_id: player,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(wire),
        },
        at(ms),
        1,
    );
    log.response(&response);
}
fn report(
    engine: &mut Engine<Vec<u8>>,
    log: &mut Transcript,
    player: u16,
    fields: &player_tracking::ClientCharacterFields,
    ms: u64,
) {
    let wire = replication::multiplayer::CharacterOwnerDelta {
        sequence: actor(engine, player).latest_owner_sequence + 1,
        timestamp_ms: ms as u32,
        player,
        fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    event(engine, log, player, &wire, ms);
}
pub(crate) fn kill_self(player: u16) -> Vec<u8> {
    let mut wire = 0x0215u16.to_be_bytes().to_vec();
    wire.extend((0x0380_0000 | u32::from(player)).to_be_bytes());
    wire
}
pub(crate) fn blast(engine: &mut Engine<Vec<u8>>, character_id: u32, generation: u32) {
    let target = acquisition_character_effects::Target {
        character_id,
        generation,
        world: 1,
    };
    let mut native = std::collections::BTreeMap::from([(
        character_id,
        acquisition_character_effects::NativeState {
            invulnerability: Some(0),
            associated_vehicle: Some(protocol::VictimWasMounted::NoAssociatedVehicle),
        },
    )]);
    let lethal = acquisition_character_effects::Request::VolumeLethal {
        victim_vector: [0., 1., 0.],
    };
    let candidate = engine
        .prepare_acquisition_character_effects(&[(target, lethal)], &native, at(1000))
        .unwrap();
    engine
        .install_acquisition_character_effects(candidate, &mut native)
        .unwrap();
}
pub(crate) fn claimed(player: u16) -> Claimed {
    Claimed {
        wire: Vec::new(),
        np_identity: [0; 36],
        game_info: protocol::GameInfo {
            client_index: player,
            level_name: "synthetic_arena".into(),
            start_time_ms: 0,
            attacking_faction: 1,
            defending_faction: 0,
            maximum_points: [100; 2],
            current_points: [100; 2],
            game_type: 0,
        },
    }
}

/// Player 0 dies in one way, a fourth player joins, and player 0 respawns.
fn human_life(how: &str) -> String {
    let mut engine = crate::human_kill_reward_tests::fixture();
    let engine = &mut engine;
    let mut log = Transcript::default();
    reserve(engine, 2);
    let onlooker = actor(engine, 2);
    ready(onlooker);
    onlooker.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    for player in 0..3 {
        let a = actor(engine, player);
        a.claimed = Some(claimed(player));
        a.spawn_delta = Some(Vec::new());
        a.pending_shared.clear();
    }
    let shot = native_hit(0x0380_0000, 17);
    if ["downed", "give_up", "expiry"].contains(&how) {
        event(engine, &mut log, 1, &shot, 1000);
        assert!(matches!(
            actor(engine, 0).life,
            CharacterLife::Incapacitated { .. }
        ));
    }
    match how {
        "bullet" => {
            engine.incapacitation_rules = None;
            event(engine, &mut log, 1, &shot, 1000);
        }
        "kill_self" => event(engine, &mut log, 0, &kill_self(0), 1000),
        "ordered" => {
            // The death waits behind an update that is still queued.
            let filler = replication::multiplayer::CharacterRemoval {
                sequence: 1,
                timestamp_ms: 1,
                player: 9,
            }
            .encode_with_profile(engine.wire_profile)
            .unwrap();
            let victim = actor(engine, 0);
            victim.ordered_health_pending = true;
            victim.pending_shared.push_back(filler);
            event(engine, &mut log, 0, &kill_self(0), 1000);
        }
        "give_up" => {
            let fields = player_tracking::ClientCharacterFields {
                state: Some(replication::CharacterState {
                    state: 7,
                    stance: 0,
                    user_data: [3, 2, 0],
                }),
                ..Default::default()
            };
            report(engine, &mut log, 0, &fields, 1500);
        }
        "expiry" => engine.tick_incapacitation(at(8000), 1).unwrap(),
        "blast" => blast(engine, 0x0380_0000, 4),
        "downed" => {}
        other => panic!("{other}"),
    }
    if how != "downed" {
        assert!(matches!(
            actor(engine, 0).life,
            CharacterLife::AwaitingRespawn { .. }
        ));
    }
    log.queues(engine);
    reserve(engine, 3);
    actor(engine, 3).claimed = Some(claimed(3));
    event(engine, &mut log, 3, &[0, 6, 0x80], 8100);
    for body in [&[0, 0][..], &[0]] {
        // A message no gameplay rule reads.
        event(engine, &mut log, 1, &[&[0x02, 0x1e], body].concat(), 8150);
    }
    event(engine, &mut log, 0, &0x0211u16.to_be_bytes(), 8200);
    for ms in (8300..20_000).step_by(300) {
        for player in 0..4 {
            report(engine, &mut log, player, &Default::default(), ms);
        }
    }
    assert!(actor(engine, 0).life.is_alive(), "{how}: respawned");
    log.finish()
}

/// One bot dies in one way in front of a player who knows it.
fn bot_death(how: &str) -> String {
    let (mut engine, target) = bots::shooting_range();
    let engine = &mut engine;
    let mut log = Transcript::default();
    let player = engine.active.as_mut().unwrap();
    ready(player);
    player.pending_shared.clear();
    let id = player.reservation.id.clone();
    engine.bot_registry.known_for_test(&id).insert(target);
    let generation = bots::generation(engine, target);
    let hurt = |engine: &Engine<Vec<u8>>, health_quarter_points| replication::CharacterDamage {
        health_quarter_points,
        conditions: 0,
        ..engine.bot_registry.bots[&target].damage
    };
    if ["finished", "bled_out", "revived"].contains(&how) {
        bots::shoot(engine, target, 1000);
    }
    match how {
        "outright" => {
            bots::queue_grenade(engine, target, 40., true);
            bots::owner_update(engine, 1000);
        }
        "finished" => {
            bots::queue_grenade(engine, target, 90., true);
            bots::owner_update(engine, 1200);
        }
        "bled_out" => engine
            .bleed_out_bot(target, "no_medic_in_range", at(1900), 1)
            .unwrap(),
        "revived" => {
            let damage = hurt(engine, 160);
            engine
                .commit_bot_revive(target, generation, damage, at(1500))
                .unwrap();
        }
        "blast" => blast(engine, 0x0380_0000 | u32::from(target), generation),
        "external" => {
            let damage = hurt(engine, 0);
            engine
                .apply_bot_damage(target, generation, damage, at(1000))
                .unwrap();
        }
        other => panic!("{other}"),
    }
    let dead = engine.bot_registry.bots[&target].health == 0;
    assert_eq!(dead, how != "revived");
    let active = engine.active.as_ref().unwrap();
    for packet in &active.replication_history {
        log.add(0, packet);
    }
    log.queues(engine);
    // The player's client starts over, then the bot lives again.
    engine.bot_registry.known_for_test(&id).clear();
    for ms in (2000..40_000).step_by(250) {
        engine.tick_bots(at(ms), 1).unwrap();
        log.queues(engine);
        actor(engine, 0).pending_shared.clear();
    }
    assert!(engine.bot_registry.bots[&target].health > 0, "{how}: alive");
    log.finish()
}

/// SplitMix64.
pub(crate) struct Rng(pub(crate) u64);
impl Rng {
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }
    pub(crate) fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.below(from.len())])
    }
}

/// Put `player` into the first squad of `team`, with that side's faction.
pub(crate) fn take_side(engine: &mut Engine<Vec<u8>>, player: u16, team: u16) {
    let squad = engine.spawn_catalog.as_ref().unwrap().for_squad(team * 16);
    let faction = side_faction(engine, team as u8);
    let actor = actor(engine, player);
    actor.squad_catalog = squad.unwrap().into();
    actor.reservation.character.faction = faction;
}
/// Team 0 attacks and team 1 defends.
pub(crate) fn side_faction(engine: &Engine<Vec<u8>>, team: u8) -> u8 {
    let profile = engine.match_profile();
    [profile.attacking_faction, profile.defending_faction][usize::from(team)]
}

/// Three players and three bots die, respawn, use the deploy screen and send
/// the unknown message in a random order; a fourth player joins on the way.
fn crowd(seeds: std::ops::Range<u64>) -> String {
    let mut log = Transcript::default();
    let mut revived = 0;
    for seed in seeds {
        let mut rng = Rng(seed);
        let mut engine = crate::bot_registry::identity_tests::engine("Synthetic Crowd");
        let names: Vec<_> = (0..8)
            .map(|i| json!({"name":format!("Crowd {i}")}))
            .collect();
        engine.bot_names = crate::bot_names::Catalog::from_json(
            &serde_json::to_vec(&json!({"entries":names})).unwrap(),
        )
        .unwrap();
        engine.maximum_players = 8;
        engine.max_log = MAX_LOG;
        let slots: Vec<_> = (0..6)
            .map(|i| json!({"team":i % 2,"position":{"x":3. + (i % 2) as f32,"y":0.,"z":1. + (i / 2) as f32}}))
            .collect();
        let config = serde_json::from_value(json!({"format":"mag_bot_population_v1",
            "map_name":"synthetic_arena","firearms":{"enabled":false},"slots":slots}))
        .unwrap();
        engine.item_catalog = crate::bot_registry::identity_tests::with_bootstrap_loadouts(
            crate::human_kill_reward_tests::bot_firearm_items(),
            &[0, 1, 2],
        )
        .into();
        let mut engine = engine.with_bot_population(config, 6).unwrap();
        let engine = &mut engine;
        for player in 0..3 {
            reserve_faction(engine, player, 2);
            take_side(engine, player, player % 2);
            ready(actor(engine, player));
        }
        engine
            .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
            .unwrap();
        engine.match_started = true;
        for player in 0..3 {
            let a = actor(engine, player);
            a.claimed = Some(claimed(player));
            a.spawn_delta = Some(Vec::new());
            a.objective_delta = None; // This world has no objectives.
            a.life = CharacterLife::Alive {
                generation: 1,
                health_quarter_points: 400,
            };
            a.pending_shared.clear();
        }
        let mut players = vec![0, 1, 2];
        let mut now = 1000;
        for step in 0..60 {
            now += [0, 10, 100, 700, 2600, 9000, 9000][rng.below(7)];
            for a in actors(engine) {
                a.last_event = at(now);
            }
            if step == 25 {
                players.push(6);
                reserve_faction(engine, 6, 2);
                take_side(engine, 6, 1);
                let joiner = actor(engine, 6);
                joiner.claimed = Some(claimed(6));
                joiner.last_event = at(now);
                joiner.emplacement_creation = Some(Vec::new());
                event(engine, &mut log, 6, &[0, 6, 0x80], now);
                actor(engine, 6).entered_game = true;
            }
            let player = rng.pick(&players).unwrap();
            match rng.below(9) {
                0 | 1 if actor(engine, player).life.is_alive() => {
                    event(engine, &mut log, player, &kill_self(player), now);
                }
                2 => {
                    let living: Vec<_> = engine
                        .bot_registry
                        .bots
                        .iter()
                        .filter(|(_, bot)| bot.health > 0)
                        .map(|(&id, bot)| (id, bot.target.runtime.unwrap().generation, bot.damage))
                        .collect();
                    if let Some((id, generation, last)) = rng.pick(&living) {
                        let damage = replication::CharacterDamage {
                            health_quarter_points: 0,
                            conditions: 0,
                            ..last
                        };
                        engine
                            .apply_bot_damage(id, generation, damage, at(now))
                            .unwrap();
                    }
                }
                3 | 4 => {
                    let dead = |engine: &Engine<Vec<u8>>| {
                        let bots = engine.bot_registry.bots.values();
                        bots.filter(|bot| bot.health == 0).count()
                    };
                    let before = dead(engine);
                    engine.tick_bots(at(now), 1).unwrap();
                    revived += before - dead(engine);
                }
                5 => {
                    // Only a client without a living character is not ready.
                    let life = actor(engine, player).life.damage_health();
                    let ready = rng.below(2) == 0 || life.is_some();
                    let ready = if ready { 0x80 } else { 0 };
                    event(engine, &mut log, player, &[0, 6, ready], now);
                }
                6 => event(engine, &mut log, player, &[0x02, 0x1e, 0, 0], now),
                _ => report(engine, &mut log, player, &Default::default(), now),
            }
        }
        log.queues(engine);
    }
    assert!(revived >= 20, "bots respawned {revived} times");
    log.finish()
}

#[test]
fn what_clients_are_sent_around_deaths_stays_as_it_is() {
    let expected = [
        ("human bullet", "148:0f3b2148d2cef587"),
        ("human kill_self", "144:651401b300310fc8"),
        ("human ordered", "145:dcb2ebc687872e49"),
        ("human give_up", "151:345a3d0246ae751c"),
        ("human expiry", "154:fe3d5c0321a92d5e"),
        ("human blast", "144:a101617de3786cd4"),
        ("human downed", "149:19566b1ede33f380"),
        ("bot outright", "4:f1a021a9c9c8929c"),
        ("bot finished", "5:7e679702f1bb5cca"),
        ("bot bled_out", "6:6c210368e50efde5"),
        ("bot revived", "5:425db7cb94305f66"),
        ("bot blast", "5:202bbdfc1f348519"),
        ("bot external", "5:f8571f32fa1c4e46"),
        ("crowd", "4056:3a2563a6f2dd0258"),
    ];
    let found: Vec<_> = expected
        .iter()
        .map(|(case, _)| {
            let digest = match case.split_once(' ') {
                Some(("human", how)) => human_life(how),
                Some((_, how)) => bot_death(how),
                None => crowd(0..20),
            };
            (*case, digest)
        })
        .collect();
    let expected = expected.map(|(case, digest)| (case, digest.to_owned()));
    assert_eq!(found, expected, "{found:#?}");
}
