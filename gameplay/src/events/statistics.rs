//! Match combat counters are gameplay state, separate from account XP receipts.
//! Native0204 uses absolute values and the low16 character index.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

// Original retail CharacterStatType table / scoreboard receiver. These are wire
// identities, not configurable balance values.
const KILLS: u8 = 10;
use firearm_assists::STAT as ASSISTS;
const DEATHS: u8 = 12;
const SUICIDES: u8 = 13;
const FRIENDLY_KILLS: u8 = 14;

#[derive(Default)]
pub(super) struct StatisticsPlan {
    increments: BTreeMap<(String, u8), i32>,
    updates: BTreeMap<String, BTreeMap<u8, i32>>,
    /// (killer reservation, killer index, killer team, victim team) of each
    /// kill a human made, for Escalation's Enemy Faction Killer.
    kills: Vec<(String, u16, u8, u8)>,
}
fn increment(plan: &mut EventPlan, actor: &Active, stat: u8) {
    let value = plan
        .statistics
        .increments
        .entry((actor.reservation.id.clone(), stat))
        .or_default();
    *value = value.saturating_add(1);
}

pub(super) fn firearm_assists(plan: &mut EventPlan, assists: &firearm_assists::Plan) {
    for reservation in assists.humans() {
        let value = plan
            .statistics
            .increments
            .entry((reservation.to_owned(), ASSISTS))
            .or_default();
        *value = value.saturating_add(1);
    }
}

pub(crate) fn plan_bot_firearm_assists<W: Write>(
    engine: &Engine<W>,
    assists: &firearm_assists::Plan,
    victim_position: Option<[f32; 3]>,
) -> Result<CharacterEffectConsequences, &'static str> {
    let mut plan = EventPlan::default();
    firearm_assists(&mut plan, assists);
    let rewards = assists.rewards(engine, victim_position, frago::Frame::default());
    stage_with_source(engine, &mut plan, true)?;
    Ok(CharacterEffectConsequences {
        statistics: plan.statistics,
        rewards,
        messages: plan.messages,
        denial: None,
    })
}
/// The represented opposing target has no authenticated victim account. Its
/// accepted lethal hit still counts for the attacking character, as native does.
pub(super) fn target_killed(plan: &mut EventPlan, killer: &Active, victim_team: u8) {
    plan.statistics.kills.push((
        killer.reservation.id.clone(),
        killer.reservation.player,
        killer.team(),
        victim_team,
    ));
    increment(
        plan,
        killer,
        if killer.team() == victim_team {
            FRIENDLY_KILLS
        } else {
            KILLS
        },
    );
}
pub(super) fn resuscitated(plan: &mut EventPlan, healer: &Active) {
    increment(plan, healer, 34);
}
pub(super) fn finished(plan: &mut EventPlan, killer: &Active, victim_team: u8) {
    if killer.team() != victim_team {
        increment(plan, killer, 24);
    }
}
fn died<W: Write>(
    engine: &Engine<W>,
    plan: &mut EventPlan,
    victim: &Active,
    damage: replication::CharacterDamage,
    authoritative_source: bool,
) {
    increment(plan, victim, DEATHS);
    let victim_id = 0x03800000 | u32::from(victim.reservation.player);
    if damage.last_attacker == victim_id {
        increment(plan, victim, SUICIDES);
    } else if let Some(killer) = engine.active.iter().chain(engine.peers.values()).find(|a| {
        a.reservation.world == victim.reservation.world
            && (0x03800000 | u32::from(a.reservation.player)) == damage.last_attacker
    }) {
        // Native hits and grenade queues belong to the currently authenticated
        // source actor. A full handle naming a different admitted human does
        // not transfer this event's kill ownership to that human.
        if !authoritative_source
            && !engine
                .active
                .as_ref()
                .is_some_and(|owner| owner.reservation.id == killer.reservation.id)
        {
            return;
        }
        target_killed(plan, killer, victim.team());
        if killer.team() != victim.team()
            && let CharacterLife::Alive {
                generation,
                health_quarter_points,
            } = victim.life
            && health_quarter_points > 0
            && let Some(recipient) = progression::RewardRecipient::from_active(killer)
        {
            let staged_deaths = plan
                .statistics
                .increments
                .get(&(victim.reservation.id.clone(), DEATHS))
                .copied()
                .unwrap_or(0);
            let ordinal = victim
                .reward_statistics
                .get(&DEATHS)
                .copied()
                .unwrap_or(0)
                .checked_add(staged_deaths)
                .filter(|value| *value > 0);
            if let Some(ordinal) = ordinal {
                let frame = plan.frago_frame(engine);
                let reward = engine.frago_combat_reward(
                    recipient.human_killed(&victim.reservation, generation, ordinal),
                    killer,
                    engine.frago_character_position(victim, frame),
                    frame,
                );
                plan.combat.new_rewards.push(reward);
            } else {
                // Continue damage/stat publication, but never alias a saturated
                // or corrupt ordinal to a previous reward receipt.
                plan.gameplay_denial = Some("human_kill_reward_invalid_collapse_ordinal");
            }
        }
    }
}
pub(crate) struct BotKilledHuman {
    reservation: String,
    world: u32,
    player: u16,
    generation: u32,
    previous: i32,
    deaths: i32,
    messages: Vec<OutboundMessage>,
}

/// Prepare only the authenticated victim's death statistic and scoreboard row.
pub(crate) fn plan_bot_killed_human<W: Write>(
    engine: &Engine<W>,
    victim: &Active,
    generation: u32,
) -> Result<BotKilledHuman, &'static str> {
    let previous = victim.reward_statistics.get(&DEATHS).copied().unwrap_or(0);
    let deaths = previous.saturating_add(1);
    let world = victim.reservation.world;
    let player = victim.reservation.player;
    let wire = protocol::StatUpdate {
        character_index: player,
        stats: [KILLS, ASSISTS, DEATHS]
            .into_iter()
            .map(|stat| protocol::StatValue {
                stat,
                value: if stat == DEATHS {
                    deaths
                } else {
                    victim.reward_statistics.get(&stat).copied().unwrap_or(0)
                },
            })
            .collect(),
    }
    .encode_with_profile(victim.wire_profile)?;
    let messages = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .filter(|a| {
            a.reservation.world == world && a.ready_for_updates && a.initial_objects.is_some()
        })
        .map(|a| OutboundMessage {
            reservation_id: a.reservation.id.clone(),
            world_id: world,
            player_id: a.reservation.player,
            plugin_id: 1,
            payload_hex: protocol::encode_hex(&wire),
        })
        .collect();
    Ok(BotKilledHuman {
        reservation: victim.reservation.id.clone(),
        world,
        player,
        generation,
        previous,
        deaths,
        messages,
    })
}

impl BotKilledHuman {
    pub(crate) fn install<W: Write>(
        self,
        engine: &mut Engine<W>,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let victim = engine.active.as_mut().filter(|actor| actor.reservation.id == self.reservation)
            .or_else(|| engine.peers.get_mut(&self.reservation))
            .filter(|actor| {
                actor.reservation.world == self.world && actor.reservation.player == self.player
                    && matches!(actor.life,
                        CharacterLife::Incapacitated { generation, .. }
                        | CharacterLife::AwaitingRespawn { generation } if generation == self.generation)
                    && actor.reward_statistics.get(&DEATHS).copied().unwrap_or(0) == self.previous
            })
            .ok_or("stale_bot_victim_statistic")?;
        victim.reward_statistics.insert(DEATHS, self.deaths);
        Ok(self.messages)
    }
}
pub(super) fn stage<W: Write>(
    engine: &Engine<W>,
    plan: &mut EventPlan,
) -> Result<(), &'static str> {
    stage_with_source(engine, plan, false)
}
fn stage_with_source<W: Write>(
    engine: &Engine<W>,
    plan: &mut EventPlan,
    authoritative_source: bool,
) -> Result<(), &'static str> {
    if plan.rejection.is_some() {
        return Ok(());
    }
    let active = engine
        .active
        .as_ref()
        .or_else(|| {
            authoritative_source
                .then(|| engine.peers.values().next())
                .flatten()
        })
        .ok_or("no_reservation")?;
    // Current scoreboard repair targets retail. Legacy prototype fixtures retain
    // their earlier single-reply behavior; they are not live retail acceptance.
    if active.wire_profile.application_id() != 20231 {
        return Ok(());
    }
    if active.life.is_alive()
        && plan.combat.new_life.is_some_and(|life| !life.is_alive())
        && let Some(damage) = plan.combat.new_damage_model
    {
        died(engine, plan, active, damage, authoritative_source);
    }
    let mut seen = BTreeSet::new();
    for (id, generation, damage) in plan.combat.peer_damage.clone() {
        if damage.health_quarter_points != 0 || !seen.insert((id.clone(), generation)) {
            continue;
        }
        if let Some(victim) = engine.peers.get(&id)
            && matches!(victim.life, CharacterLife::Alive { generation:g,.. } if g == generation)
        {
            died(engine, plan, victim, damage, authoritative_source);
        }
    }
    let actors: Vec<_> = engine.active.iter().chain(engine.peers.values()).collect();
    for ((id, stat), delta) in &plan.statistics.increments {
        let Some(actor) = actors.iter().find(|a| &a.reservation.id == id) else {
            continue;
        };
        // When the hull receipt owns this counter, a career observation of
        // the same lethal hit must not add another one before its ACK.
        if *stat == crate::vehicle_rewards::DESTROYED_STAT
            && engine.v212.is_some()
            && actor
                .reservation
                .character
                .vehicle_destroyed_rewards_enabled
                == Some(true)
        {
            continue;
        }
        let value = actor
            .reward_statistics
            .get(stat)
            .copied()
            .unwrap_or(0)
            .saturating_add(*delta);
        plan.statistics
            .updates
            .entry(id.clone())
            .or_default()
            .insert(*stat, value);
    }
    let initial = plan.replication.initial_objects.is_some();
    for actor in &actors {
        let changed = plan.statistics.updates.get(&actor.reservation.id);
        // An assist-only change uses the creation-ordered shared reply budget.
        // Existing full rows retain the current absolute assist value.
        if !initial && changed.is_none_or(|stats| stats.len() == 1 && stats.contains_key(&ASSISTS))
        {
            continue;
        }
        if actor.initial_objects.is_none()
            && !(initial && actor.reservation.id == active.reservation.id)
        {
            continue;
        }
        let mut stat_ids: BTreeSet<_> = [KILLS, ASSISTS, DEATHS]
            .into_iter()
            .chain(changed.into_iter().flat_map(|m| m.keys().copied()))
            .collect();
        if initial {
            stat_ids.extend(actor.reward_statistics.keys().copied());
            if actor.match_experience > 0 {
                stat_ids.insert(2);
            }
        }
        let stats = stat_ids
            .into_iter()
            .map(|stat| protocol::StatValue {
                stat,
                value: if stat == 2 {
                    actor.match_experience.min(i32::MAX as u32) as i32
                } else {
                    changed
                        .and_then(|m| m.get(&stat))
                        .or_else(|| actor.reward_statistics.get(&stat))
                        .copied()
                        .unwrap_or(0)
                },
            })
            .collect();
        let wire = protocol::StatUpdate {
            character_index: actor.reservation.player,
            stats,
        }
        .encode_with_profile(actor.wire_profile)?;
        for recipient in &actors {
            let newly_ready = initial && recipient.reservation.id == active.reservation.id;
            if recipient.reservation.world != actor.reservation.world
                || (!newly_ready
                    && (!recipient.ready_for_updates || recipient.initial_objects.is_none()))
            {
                continue;
            }
            // On join, existing recipients need only the newcomer's current row;
            // the newcomer receives every existing row's current totals.
            if changed.is_none()
                && initial
                && !newly_ready
                && actor.reservation.id != active.reservation.id
            {
                continue;
            }
            plan.messages.push(OutboundMessage {
                reservation_id: recipient.reservation.id.clone(),
                world_id: recipient.reservation.world,
                player_id: recipient.reservation.player,
                plugin_id: 1,
                payload_hex: protocol::encode_hex(&wire),
            });
        }
    }
    Ok(())
}
pub(super) fn commit<W: Write>(engine: &mut Engine<W>, plan: StatisticsPlan) {
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        if let Some(stats) = plan.updates.get(&actor.reservation.id) {
            actor.reward_statistics.extend(stats);
        }
    }
    // Only kills whose statistic was staged count (a rejected or legacy
    // event stages none). Outside Escalation this does nothing.
    for (reservation, killer, killer_team, victim_team) in plan.kills {
        if plan
            .updates
            .get(&reservation)
            .is_some_and(|stats| stats.contains_key(&KILLS))
        {
            engine.escalation_kill(killer, killer_team, victim_team);
        }
    }
}

/// Consequences of a source-qualified immediate world damage call. This is
/// independent of whichever human currently occupies Engine::active; ordinary
/// owner events retain their authenticated-source guard above.
pub(crate) struct CharacterEffectConsequences {
    statistics: StatisticsPlan,
    rewards: Vec<progression::RewardEvent>,
    messages: Vec<OutboundMessage>,
    denial: Option<&'static str>,
}
impl CharacterEffectConsequences {
    pub(crate) fn audit(&self) -> Value {
        json!({"rewards":self.rewards,"messages":self.messages,"gameplay_denial":self.denial})
    }
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        progression::check_rewards(&self.rewards)
    }
    pub(crate) fn commit<W: Write>(self, engine: &mut Engine<W>) -> Vec<OutboundMessage> {
        commit(engine, self.statistics);
        engine.commit_rewards(self.rewards);
        self.messages
    }
}
pub(crate) struct CharacterEffectInput {
    pub world: u32,
    pub victim_id: u16,
    pub generation: u32,
    pub attacker: u32,
    pub damage: replication::CharacterDamage,
    pub life: Option<CharacterLife>,
    pub now: Duration,
}
pub(crate) fn plan_character_effect_consequences<W: Write>(
    engine: &Engine<W>,
    input: CharacterEffectInput,
) -> Result<CharacterEffectConsequences, &'static str> {
    let CharacterEffectInput {
        world,
        victim_id,
        generation,
        attacker,
        damage,
        life,
        now,
    } = input;
    let mut plan = EventPlan::default();
    let humans = || engine.active.iter().chain(engine.peers.values());
    let victim =
        humans().find(|a| a.reservation.world == world && a.reservation.player == victim_id);
    if let Some(victim) = victim {
        if engine
            .active
            .as_ref()
            .is_some_and(|a| a.reservation.id == victim.reservation.id)
        {
            plan.combat.new_life = life;
            plan.combat.new_damage_model = Some(damage);
        } else {
            plan.combat
                .peer_damage
                .push((victim.reservation.id.clone(), generation, damage));
        }
        if matches!(victim.life, CharacterLife::Incapacitated { downed, .. } if !downed.is_expired(now))
            && matches!(life, Some(CharacterLife::AwaitingRespawn { .. }))
            && let Some(killer) = humans().find(|a| {
                a.reservation.world == world
                    && attacker == (0x0380_0000 | u32::from(a.reservation.player))
            })
        {
            finished(&mut plan, killer, victim.team());
            if killer.team() != victim.team()
                && let Some(recipient) = progression::RewardRecipient::from_active(killer)
            {
                plan.combat.new_rewards.push(recipient.event(
                    format!(
                        "world-finish-{}-{}-{generation}-{}",
                        killer.reservation.id,
                        victim.reservation.id,
                        victim.reward_statistics.get(&DEATHS).copied().unwrap_or(0)
                    ),
                    progression::RewardKind::EnemyFinished,
                    1,
                ));
            }
        }
    } else if damage.health_quarter_points == 0
        && let Some(bot) = engine.bot_registry.bots.get(&victim_id)
        && bot.health > 0
        && let Some(killer) = humans().find(|a| {
            a.reservation.world == world
                && damage.last_attacker == (0x0380_0000 | u32::from(a.reservation.player))
        })
    {
        target_killed(&mut plan, killer, bot.target.squad.team());
        if killer.team() != bot.target.squad.team()
            && let Some(recipient) = progression::RewardRecipient::from_active(killer)
        {
            let reward = engine.frago_combat_reward(
                recipient.bot_killed_collapse(victim_id, generation, bot.revivals),
                killer,
                bot.target.runtime.map(|r| crate::frago::point(r.position)),
                plan.frago_frame(engine),
            );
            plan.combat.new_rewards.push(reward);
        }
    } else if let Some(bot) = engine.bot_registry.bots.get(&victim_id)
        && bot.downed.is_some_and(|d| !d.state.is_expired(now))
        && matches!(life, Some(CharacterLife::AwaitingRespawn { .. }))
        && let Some(killer) = humans().find(|a| {
            a.reservation.world == world
                && attacker == (0x0380_0000 | u32::from(a.reservation.player))
        })
    {
        let team = bot.target.squad.team();
        finished(&mut plan, killer, team);
        if killer.team() != team
            && let Some(recipient) = progression::RewardRecipient::from_active(killer)
        {
            plan.combat.new_rewards.push(recipient.event(
                format!(
                    "world-finish-{}-bot-{victim_id:04x}-{generation:08x}-{}",
                    killer.reservation.id, bot.revivals
                ),
                progression::RewardKind::EnemyFinished,
                1,
            ));
        }
    }
    // A bot-only world has no human counters or XP recipients to publish.
    if humans().next().is_some() {
        stage_with_source(engine, &mut plan, true)?;
    }
    if engine.match_terminal.is_some() {
        plan.combat.new_rewards.clear();
    }
    progression::check_rewards(&plan.combat.new_rewards)?;
    Ok(CharacterEffectConsequences {
        statistics: plan.statistics,
        rewards: plan.combat.new_rewards,
        messages: plan.messages,
        denial: plan.gameplay_denial,
    })
}

#[test]
fn vehicle_destroyed_xp_only_the_receipt_counts_the_hull_when_enabled() {
    for enabled in [false, true] {
        let mut engine = crate::human_kill_reward_tests::fixture();
        engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
            crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            Default::default(),
        ));
        let actor = engine.active.as_mut().unwrap();
        actor
            .reservation
            .character
            .vehicle_destroyed_rewards_enabled = Some(enabled);
        let mut plan = EventPlan::new(actor);
        increment(&mut plan, actor, 18);
        increment(&mut plan, actor, 19);
        stage(&engine, &mut plan).unwrap();
        commit(&mut engine, plan.statistics);
        let stats = &engine.active.as_ref().unwrap().reward_statistics;
        assert_eq!(stats.get(&18).copied(), (!enabled).then_some(1));
        assert_eq!(stats.get(&19), Some(&1));
    }
}
