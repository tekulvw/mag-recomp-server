//! SYNTHETIC checks that an exchange and the lives after it reach every client
//! in the server's order. Invented players, kits, positions and timings.
use super::*;
use crate::spawn_progression::tests::reserve_faction;
use player_tracking::ClientCharacterFields as Fields;
use std::collections::BTreeMap;

/// The current inventory each client has for each character, taken over from
/// what it is sent, in order.
#[derive(Clone, Default)]
struct Clients(BTreeMap<(u16, u16), InventoryHandle>);
impl Clients {
    /// Everybody holds what the server has now.
    fn informed(engine: &Engine<Vec<u8>>, clients: &[u16]) -> Self {
        let server = handles(engine);
        Self(
            clients
                .iter()
                .flat_map(|&client| server.iter().map(move |(&who, &h)| ((client, who), h)))
                .collect(),
        )
    }
    fn get(&mut self, mail: &Mail) {
        for (client, seen) in mail {
            if let Some(handle) = seen.handle {
                self.0.insert((*client, seen.character), handle);
            }
        }
    }
    /// Every client with nothing left in its queue agrees with the server,
    /// except on bots whose snapshot it waits for since its deploy screen.
    fn check(&self, engine: &Engine<Vec<u8>>, step: &str) -> usize {
        let server = handles(engine);
        let mut checked = 0;
        for (&(client, who), handle) in &self.0 {
            if let Some(current) = server.get(&who)
                && actor(engine, client).pending_shared.is_empty()
                && (!engine.bot_registry.bots.contains_key(&who)
                    || engine
                        .bot_registry
                        .known_bots(&name(client))
                        .is_some_and(|bots| bots.contains(&who)))
            {
                assert_eq!(handle, current, "client {client}, character {who}, {step}");
                checked += 1;
            }
        }
        checked
    }
}
/// The server's current inventory of every character.
fn handles(engine: &Engine<Vec<u8>>) -> BTreeMap<u16, InventoryHandle> {
    let humans = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .filter_map(|a| Some((a.reservation.player, a.current_inventory_handle?)));
    let bots = engine.bot_registry.bots.iter();
    humans
        .chain(bots.map(|(&id, bot)| (id, bot.target.loadout.handle)))
        .collect()
}
/// An engine-side event, with what the clients get from it.
fn post(engine: &mut Engine<Vec<u8>>, player: u16, payload: &[u8], ms: u64) -> Mail {
    let sent = event(engine, player, payload, ms).messages;
    let mut mail = Mail::new();
    for message in sent {
        let packet = protocol::decode_hex(&message.payload_hex);
        for wire in dialect(SWAP).unwrap().outbound(&packet).messages {
            mail.extend(read_212(&wire).map(|seen| (message.player_id, seen)));
        }
    }
    mail
}
fn ready_for_updates(ready: bool) -> [u8; 3] {
    [0, 6, if ready { 0x80 } else { 0 }]
}
fn handle(update_id: u8, inventory_index: u8) -> InventoryHandle {
    InventoryHandle {
        update_id,
        inventory_index,
    }
}
/// `client`'s updates of `character`'s current inventory, in order.
fn handles_for(client: u16, character: u16, mail: &Mail) -> Vec<InventoryHandle> {
    mail.iter()
        .filter(|(to, seen)| *to == client && seen.character == character)
        .filter_map(|(_, seen)| seen.handle)
        .collect()
}
/// `player` is dead and its next wave is due; returns when.
fn wave_due(engine: &mut Engine<Vec<u8>>, player: u16, ms: u64) -> u64 {
    if actor(engine, player).pending_spawn_deadline.is_none() {
        event(engine, player, &0x0211u16.to_be_bytes(), ms);
    }
    let wave = actor(engine, player).pending_spawn_deadline.unwrap();
    assert!(!actor(engine, player).life.is_alive());
    ms.max(wave.as_millis() as u64)
}
fn give_secondary(engine: &mut Engine<Vec<u8>>, player: u16) {
    let character = &mut actor_mut(engine, player).reservation.character;
    character.loadouts.as_mut().unwrap().inventories[0][1] = Some(RIFLE);
}
/// `player` draws its second weapon, naming the inventory its client has, and
/// shoots `target`.
fn secondary_works(
    engine: &mut Engine<Vec<u8>>,
    clients: &Clients,
    player: u16,
    target: u16,
    ms: u64,
) {
    let secondary = InventoryItem {
        gear_slot: 1,
        ..full(clients.0[&(player, player)].update_id, 9)
    };
    let drawn = Fields {
        state: state(1, [0; 3]),
        secondary: Some(secondary),
        primary_equipped: Some(false),
        ..Default::default()
    };
    report(engine, player, &drawn, ms);
    assert_eq!(actor(engine, player).observed_secondary, Some(secondary));
    assert!(!actor(engine, player).primary_equipped);
    actor_mut(engine, target).life = CharacterLife::Alive {
        generation: 4,
        health_quarter_points: 400,
    };
    let mut shot = combat::native_hit(0x0380_0000 | u32::from(target), ms as u32);
    shot[2] = 1; // from the second weapon
    event(engine, player, &shot, ms + 10);
    assert_eq!(health(engine, target), 400 - 160, "40 HP");
}

#[test]
fn a_body_that_respawns_with_the_swap_still_queued_gets_the_swap_first() {
    let mut engine = world(SWAP);
    give_secondary(&mut engine, 0);
    kill_enemy(&mut engine, 1000);
    let now = wave_due(&mut engine, 0, 1000);
    let mut clients = Clients::informed(&engine, &[0, 1, 2]);
    ask(&mut engine, LOOTER, 0, now);
    let mail = report(&mut engine, 0, &Default::default(), now + 1);
    assert!(actor(&engine, 0).life.is_alive(), "on this very wave");
    clients.get(&mail);
    assert_eq!(handles_for(0, 0, &mail), [handle(2, 5), handle(3, 0)]);
    assert_eq!(clients.check(&engine, "after the respawn"), 12);
    secondary_works(&mut engine, &clients, 0, LOOTER, now + 100);
}

#[test]
fn a_looter_that_respawns_with_its_swap_still_queued_gets_the_swap_first() {
    let mut engine = world(SWAP);
    give_secondary(&mut engine, LOOTER);
    let mut clients = Clients::informed(&engine, &[0, 1, 2]);
    // Nobody is sent anything between the swap and the new life.
    ask(&mut engine, LOOTER, BOT, 1000);
    let looter = actor_mut(&mut engine, LOOTER);
    let (generation, _) = looter.life.damage_health().unwrap();
    looter.life = CharacterLife::AwaitingRespawn { generation };
    looter.pending_spawn_deadline = Some(at(1100));
    let mail = report(&mut engine, LOOTER, &Default::default(), 1100);
    assert!(actor(&engine, LOOTER).life.is_alive());
    clients.get(&mail);
    assert_eq!(
        handles_for(LOOTER, LOOTER, &mail),
        [handle(2, 5), handle(3, 0)]
    );
    assert_eq!(clients.check(&engine, "after the respawn"), 12);
    secondary_works(&mut engine, &clients, LOOTER, 0, 1200);
}

#[test]
fn a_client_that_was_not_ready_or_has_a_long_queue_still_respawns() {
    // The second time its queue is as long as it may get.
    for long in [false, true] {
        let mut engine = world(SWAP);
        kill_enemy(&mut engine, 1000);
        let now = wave_due(&mut engine, 0, 1000);
        let mut clients = Clients::informed(&engine, &[0, 1, 2]);
        actor_mut(&mut engine, 0).claimed = Some(claimed(0));
        clients.get(&post(&mut engine, 0, &ready_for_updates(false), now));
        ask(&mut engine, LOOTER, 0, now);
        if long {
            let filler = replication::multiplayer::CharacterRemoval {
                sequence: 1,
                timestamp_ms: 1,
                player: 60,
            }
            .encode_with_profile(engine.wire_profile)
            .unwrap();
            let body = actor_mut(&mut engine, 0);
            while body.ordinary_shared_len() < body.shared_queue_limit {
                body.queue_shared(filler.clone());
            }
        }
        for ms in [100, 200] {
            clients.get(&report(&mut engine, 0, &Default::default(), now + ms));
            assert!(!actor(&engine, 0).life.is_alive(), "on its deploy screen");
            assert!(!actor(&engine, 0).pending_shared.is_empty());
        }
        let mut mail = post(&mut engine, 0, &ready_for_updates(true), now + 1000);
        for step in 1..=20 {
            mail.extend(report(
                &mut engine,
                0,
                &Default::default(),
                now + 1000 + step,
            ));
        }
        clients.get(&mail);
        assert!(actor(&engine, 0).life.is_alive());
        assert!(!actor(&engine, 0).replication_backlogged);
        assert_eq!(handles_for(0, 0, &mail), [handle(2, 5), handle(3, 0)]);
        assert!(!actor(&engine, 0).ordered_health_pending);
        assert_eq!(clients.check(&engine, "when ready"), 12);
    }
}

/// SplitMix64.
struct Rng(u64);
impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.below(from.len())])
    }
}

const JOINER: u16 = 6;

/// Three players and three bots of a real population, all within reach.
fn crowd() -> Engine<Vec<u8>> {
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
    let items = crate::bot_registry::identity_tests::with_bootstrap_loadouts(weapons(), &[0, 1, 2]);
    engine.item_catalog = items.into();
    let mut engine = engine.with_bot_population(config, 6).unwrap();
    for (player, team) in [(0, 0), (1, 1), (2, 0)] {
        reserve_faction(&mut engine, player, 2);
        take_side(&mut engine, player, team);
        crate::spawn_progression::ready(actor_mut(&mut engine, player));
    }
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    engine.v212 = dialect(SWAP);
    engine.match_started = true;
    let bots: Vec<_> = engine.bot_registry.bots.keys().copied().collect();
    assert_eq!(bots.len(), 3);
    for player in 0..3 {
        engine
            .bot_registry
            .known_for_test(&name(player))
            .extend(&bots);
        let kit = {
            let a = actor(&engine, player);
            let character = &a.reservation.character;
            character
                .replication_loadout(&engine.item_catalog, 0, a.wire_profile)
                .unwrap()
        };
        let player = actor_mut(&mut engine, player);
        player.claimed = Some(claimed(player.reservation.player));
        player.spawn_delta = Some(Vec::new());
        // This world has no objectives.
        player.objective_delta = None;
        player.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
        player.current_inventory_handle = Some(kit.handle);
        player.observed_primary = Some(kit.primary);
        player.primary_equipped = true;
        player.spawned_loadout = Some(kit);
        player.pending_shared.clear();
    }
    for bot in engine.bot_registry.bots.values_mut() {
        bot.target.loadout.inventories[0].slots[0] = Some(FOREIGN);
        bot.target.loadout.primary.ammo_count = 30;
    }
    engine
}
fn take_side(engine: &mut Engine<Vec<u8>>, player: u16, team: u16) {
    let squad = engine.spawn_catalog.as_ref().unwrap().for_squad(team * 16);
    let faction = engine.match_profile().faction_of(team as u8).unwrap();
    let actor = actor_mut(engine, player);
    actor.squad_catalog = squad.unwrap().into();
    actor.reservation.character.faction = faction;
}
/// A fourth player loads in: it gets everybody's snapshot and then plays.
fn join(engine: &mut Engine<Vec<u8>>, ms: u64) -> Mail {
    reserve_faction(engine, JOINER, 2);
    take_side(engine, JOINER, 1);
    let joiner = actor_mut(engine, JOINER);
    joiner.claimed = Some(claimed(JOINER));
    joiner.last_event = at(ms);
    joiner.emplacement_creation = Some(Vec::new());
    let mail = post(engine, JOINER, &ready_for_updates(true), ms);
    actor_mut(engine, JOINER).entered_game = true;
    mail
}

/// Swaps, deaths, respawns, deploy screens and a late joiner in any order.
#[test]
fn every_client_ends_with_the_servers_inventories_whatever_the_order() {
    let mut totals = BTreeMap::<&str, usize>::new();
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let mut engine = crowd();
        let mut clients = Clients::informed(&engine, &[0, 1, 2]);
        let mut players = vec![0, 1, 2];
        let mut now = 1000;
        let joins_at = 10 + rng.below(30);
        let swaps_before = swapped(&engine).len();
        for step in 0..80 {
            now += [0, 10, 100, 700, 2600, 9000, 9000][rng.below(7)];
            for a in engine.active.iter_mut().chain(engine.peers.values_mut()) {
                a.last_event = at(now);
            }
            let before = handles(&engine);
            let alive: Vec<_> = players
                .iter()
                .copied()
                .filter(|&p| actor(&engine, p).life.is_alive())
                .collect();
            let bots = &engine.bot_registry.bots;
            let (living, dead): (Vec<_>, Vec<_>) =
                bots.keys().copied().partition(|id| bots[id].health > 0);
            let player = rng.pick(&players).unwrap();
            let action = if step == joins_at { 99 } else { rng.below(12) };
            let mail = match action {
                99 => {
                    players.push(JOINER);
                    let mail = join(&mut engine, now);
                    // Its own character comes with the snapshot of the world.
                    let own = handles(&engine)[&JOINER];
                    clients.0.insert((JOINER, JOINER), own);
                    mail
                }
                0..=3 => {
                    let bodies: Vec<_> = players
                        .iter()
                        .copied()
                        .filter(|p| !alive.contains(p))
                        .chain(dead)
                        .collect();
                    if let (Some(looter), Some(body)) = (rng.pick(&alive), rng.pick(&bodies)) {
                        ask(&mut engine, looter, body, now);
                    }
                    Mail::new()
                }
                4 => match rng.pick(&alive) {
                    Some(victim) => post(&mut engine, victim, &kill_self(victim), now),
                    None => Mail::new(),
                },
                5 => {
                    if let Some(id) = rng.pick(&living) {
                        let bot = &engine.bot_registry.bots[&id];
                        let generation = bot.target.runtime.unwrap().generation;
                        let damage = replication::CharacterDamage {
                            health_quarter_points: 0,
                            conditions: 0,
                            ..bot.damage
                        };
                        engine
                            .apply_bot_damage(id, generation, damage, at(now))
                            .unwrap();
                    }
                    Mail::new()
                }
                6 | 7 => {
                    engine.tick_bots(at(now), 1).unwrap();
                    Mail::new()
                }
                8 => {
                    // Somebody opens the deploy screen, or closes it again.
                    let away = players
                        .iter()
                        .copied()
                        .find(|&p| !actor(&engine, p).ready_for_updates);
                    let (player, ready) = (away.unwrap_or(player), away.is_some());
                    let mail = post(&mut engine, player, &ready_for_updates(ready), now);
                    // A world tick notices who left for the deploy screen.
                    engine.tick_bots(at(now), 1).unwrap();
                    mail
                }
                _ => report(&mut engine, player, &Default::default(), now),
            };
            clients.get(&mail);
            let context = format!("seed {seed}, step {step}, action {action}");
            *totals.entry("checked").or_default() += clients.check(&engine, &context);
            // New lives of characters whose weapon had been exchanged.
            for (who, handle) in handles(&engine) {
                if handle.inventory_index == 0 && before.get(&who).is_some_and(|b| *b != handle) {
                    let kind = if players.contains(&who) {
                        "human"
                    } else {
                        "bot"
                    };
                    *totals.entry(kind).or_default() += 1;
                }
            }
        }
        // In the end everybody is ready and up to date.
        for round in 0..6 {
            now += 1000;
            engine.tick_bots(at(now), 1).unwrap();
            for &player in &players {
                let mail = if round == 0 {
                    post(&mut engine, player, &ready_for_updates(true), now)
                } else {
                    report(&mut engine, player, &Default::default(), now)
                };
                clients.get(&mail);
            }
        }
        for &player in &players {
            // Whatever a later player's update queued for an earlier one.
            clients.get(&report(&mut engine, player, &Default::default(), now + 1));
        }
        let characters = handles(&engine).len();
        assert_eq!(
            clients.check(&engine, &format!("seed {seed}, end")),
            players.len() * characters
        );
        *totals.entry("swaps").or_default() += swapped(&engine).len() - swaps_before;
    }
    // The runs did what they are for.
    for (kind, least) in [("swaps", 150), ("human", 60), ("bot", 15)] {
        assert!(totals[kind] >= least, "{totals:?}");
    }
}
