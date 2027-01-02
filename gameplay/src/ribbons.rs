//! Retail 1793 awards. Evaluate once, on the same immutable result that
//! finalizes progression. Only the owner's committed result reaches the wire.
use crate::{Active, Engine, escalation_match_flow::StatCredit, protocol_v212::live::stat_to_v212};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write};

const CATALOG_SHA256: &str = "4c5a97b4f8398a7b3eb70940e44480f87c8680b8c281338c87ab41d37f1c24cb";
const VARIABLE: &str = "MAG_GAMEPLAY_V212_AWARDS";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Match,
    Career,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Any,
    Escalation,
    Interdiction,
}

#[derive(Debug, Deserialize)]
struct Rule {
    id: u8,
    scope: Scope,
    stat: u8,
    threshold: i64,
    cash: u32,
    xp: u32,
    mode: Mode,
}

#[derive(Debug)]
#[cfg_attr(test, derive(Deserialize))]
pub(crate) struct Catalog(Vec<Rule>);

/// Absolute values at admission. Only the stat keys used by medals matter.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Career {
    #[serde(deserialize_with = "career_totals")]
    totals: BTreeMap<u8, i64>,
    medals: Vec<u8>,
}

// Request is internally tagged. Serde buffers its nested object keys as
// strings before the chosen variant gets a chance to read numeric IDs.
fn career_totals<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<u8, i64>, D::Error> {
    use serde::de::Error;
    BTreeMap::<String, i64>::deserialize(input)?
        .into_iter()
        .map(|(key, value)| {
            let stat = key.parse::<u8>().map_err(D::Error::custom)?;
            if key != stat.to_string() || value < 0 {
                return Err(D::Error::custom("invalid career counter"));
            }
            Ok((stat, value))
        })
        .collect()
}

trait CareerInput {
    fn previous(&self, stat: u8) -> i64;
    fn already_earned(&self, id: u8) -> bool;
}

impl CareerInput for Career {
    fn previous(&self, stat: u8) -> i64 {
        self.totals.get(&stat).copied().unwrap_or_default()
    }
    fn already_earned(&self, id: u8) -> bool {
        self.medals.contains(&id)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Awards {
    ribbons: Vec<u8>,
    medals: Vec<u8>,
    cash: u32,
    pub(crate) xp: u32,
    // One contribution per statistic even if several medals use it.
    progress: BTreeMap<u8, i32>,
}

impl Catalog {
    fn read(bytes: &[u8]) -> Result<Self, &'static str> {
        // Pin the entire deterministic projection, including every price and
        // hole. A correct-looking source hash inside the JSON isn't sufficient.
        if format!("{:x}", Sha256::digest(bytes)) != CATALOG_SHA256 {
            return Err("expected the complete retail 2.12 award projection");
        }
        #[derive(Deserialize)]
        struct File {
            awards: Vec<Rule>,
        }
        serde_json::from_slice::<File>(bytes)
            .map(|file| Self(file.awards))
            .map_err(|_| "invalid award catalog")
    }

    fn evaluate(
        &self,
        game_type: i8,
        career: &impl CareerInput,
        stats: BTreeMap<u8, i32>,
    ) -> Awards {
        let mut result = Awards::default();
        for rule in &self.0 {
            match rule.mode {
                Mode::Interdiction if game_type != crate::teams::INTERDICTION_GAME_TYPE => continue,
                Mode::Escalation if game_type != crate::teams::ESCALATION_GAME_TYPE => continue,
                _ => {}
            }
            let value = stats.get(&rule.stat).copied().unwrap_or_default().max(0);
            match rule.scope {
                Scope::Match => {
                    // The engine records 134 as a flag when both faction
                    // thresholds are met. 137 counts those completed ribbons.
                    let qualified = if rule.stat == 134 {
                        stats.get(&137).is_some_and(|&count| count > 0)
                    } else {
                        i64::from(value) >= rule.threshold
                    };
                    if qualified {
                        result.ribbons.push(rule.id);
                        result.cash += rule.cash;
                        result.xp += rule.xp;
                    }
                }
                Scope::Career => {
                    if value > 0 {
                        result.progress.insert(rule.stat, value);
                    }
                    let old = career.previous(rule.stat);
                    let total = if rule.stat == 19 {
                        old.max(value.into())
                    } else {
                        old.saturating_add(value.into())
                    };
                    if total >= rule.threshold && !career.already_earned(rule.id) {
                        result.medals.push(rule.id);
                        result.xp += rule.xp;
                    }
                }
            }
        }
        result
    }
}

impl Awards {
    fn messages(&self) -> Vec<Vec<u8>> {
        [(0x025du16, &self.ribbons), (0x025e, &self.medals)]
            .into_iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(message, ids)| {
                let mut words = [0u32; 4];
                for &id in ids {
                    words[usize::from(id / 32)] |= 1 << (id % 32);
                }
                let mut out = message.to_be_bytes().to_vec();
                // The two client handlers ignore the first word.
                out.extend(0u32.to_be_bytes());
                for word in words {
                    out.extend(word.to_be_bytes());
                }
                out
            })
            .collect()
    }

    pub(crate) fn publish(
        self,
        opt: crate::protocol_v212::OptIn,
        sheet: &mut Vec<u8>,
    ) -> Vec<Vec<u8>> {
        use crate::protocol_v212::first_match::{CharacterStats, StatValue};
        if !self.ribbons.is_empty()
            && let Ok(mut row) = CharacterStats::decode(opt, sheet)
        {
            row.stats.retain(|s| !matches!(s.stat, 6 | 13));
            row.stats.push(StatValue {
                stat: 6,
                value: self.ribbons.len() as i32,
            });
            row.stats.push(StatValue {
                stat: 13,
                value: self.cash as i32,
            });
            if let Ok(encoded) = row.encode(opt) {
                *sheet = encoded;
            }
        }
        self.messages()
    }
}

// Fill missing result counters from the same round facts used by career
// statistics. An existing absolute counter already includes this outcome.
fn finish_counters(stats: &mut BTreeMap<u8, i32>, mode: i8, team: u8, winner: u8, major: bool) {
    stats.entry(89).or_insert(1);
    if team == winner && major {
        stats.entry(94).or_insert(1);
    }
    match mode {
        // Only the asymmetric profiles use team 0 for attackers and 1 for defenders.
        0..=2 => {
            let role = if team == winner { 90 } else { 92 };
            stats.entry(role + team).or_insert(1);
        }
        crate::teams::INTERDICTION_GAME_TYPE => {
            // Both post transitions credit PrimaryObjectiveSecured (1793 ID 44).
            if let Some(secured) = stats.get(&44).copied() {
                let posts = stats.entry(130).or_default();
                *posts = (*posts).max(secured);
            }
        }
        _ => {}
    }
}

/// Objective ACKs install their units on the actor. Index the outstanding
/// units once when freezing this match, including terminal callback rewards.
#[derive(Default)]
pub(crate) struct ObjectiveCredits(BTreeMap<u32, BTreeMap<u8, i32>>);

impl ObjectiveCredits {
    pub(crate) fn include(&mut self, rewards: &[crate::progression::RewardEvent]) {
        for reward in rewards {
            self.add(reward);
        }
    }

    fn add(&mut self, reward: &crate::progression::RewardEvent) {
        if let Some(stat) = reward.kind.statistic().and_then(stat_to_v212) {
            let value = self
                .0
                .entry(reward.character_id)
                .or_default()
                .entry(stat)
                .or_default();
            *value = value.saturating_add(reward.units.min(i32::MAX as u32) as i32);
        }
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn award_credits(
        &self,
        terminal: &[crate::progression::RewardEvent],
    ) -> ObjectiveCredits {
        let mut credits = ObjectiveCredits::default();
        if self.v212.is_some() && self.award_catalog.is_some() {
            for reward in self.pending_rewards.values().chain(terminal) {
                if Some(&reward.match_id) == self.reward_match_id.as_ref() {
                    credits.add(reward);
                }
            }
        }
        credits
    }

    pub fn configure_awards(&mut self) -> Result<(), String> {
        if let Some(path) = std::env::var_os(VARIABLE) {
            if self.v212_enabled.is_none() {
                return Err(format!("{VARIABLE} requires MAG_GAMEPLAY_PROTOCOL_1793=1"));
            }
            let bytes = std::fs::read(path).map_err(|e| format!("{VARIABLE}: {e}"))?;
            self.award_catalog =
                Some(Catalog::read(&bytes).map_err(|e| format!("{VARIABLE}: {e}"))?);
        }
        Ok(())
    }

    pub(crate) fn match_awards(
        &self,
        actor: &Active,
        end: &crate::match_flow::Outcome,
        preceding: &ObjectiveCredits,
        credits: impl Iterator<Item = StatCredit>,
    ) -> Option<Awards> {
        self.v212.as_ref()?;
        let catalog = self.award_catalog.as_ref()?;
        let career = actor.award_career.as_ref()?;
        let mut stats: BTreeMap<_, _> = actor
            .reward_statistics
            .iter()
            .filter_map(|(&stat, &value)| Some((stat_to_v212(stat)?, value)))
            .collect();
        if let Some(pending) = preceding.0.get(&actor.reservation.character.character_id?) {
            for (&stat, &units) in pending {
                let value = stats.entry(stat).or_default();
                *value = value.saturating_add(units);
            }
        }
        for credit in credits.filter(|c| c.character == actor.reservation.player) {
            let value = stats.entry(credit.stat).or_default();
            *value = value.saturating_add(credit.amount);
        }
        let mode = self.match_profile().game_type;
        finish_counters(&mut stats, mode, actor.team(), end.winner, end.major);
        Some(catalog.evaluate(mode, career, stats))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_counters_distinguish_attack_defence_and_neutral_posts() {
        for mode in [0, 1, 2] {
            for (team, winner, role) in [(0, 0, 90), (1, 1, 91), (0, 1, 92), (1, 0, 93)] {
                let mut stats = BTreeMap::from([(44, 2)]);
                finish_counters(&mut stats, mode, team, winner, true);
                assert_eq!(stats.get(&role), Some(&1));
                assert_eq!(stats.get(&89), Some(&1));
                assert_eq!(stats.contains_key(&94), team == winner);
                assert!(!stats.contains_key(&130));
            }
        }
        let mut captures = BTreeMap::from([(44, 2), (130, 1)]);
        finish_counters(
            &mut captures,
            crate::teams::INTERDICTION_GAME_TYPE,
            1,
            1,
            false,
        );
        assert_eq!(captures, [(44, 2), (89, 1), (130, 2)].into());
        captures.insert(44, 1);
        finish_counters(
            &mut captures,
            crate::teams::INTERDICTION_GAME_TYPE,
            1,
            1,
            false,
        );
        assert_eq!(captures.get(&130), Some(&2));
        let mut three = BTreeMap::from([(44, 2)]);
        finish_counters(&mut three, crate::teams::ESCALATION_GAME_TYPE, 2, 2, false);
        assert_eq!(three, [(44, 2), (89, 1)].into());
    }

    #[test]
    fn one_bit_per_match_and_career_with_prior_progress() {
        let catalog = Catalog(vec![
            Rule {
                id: 33,
                scope: Scope::Match,
                stat: 14,
                threshold: 2,
                cash: 25,
                xp: 5,
                mode: Mode::Any,
            },
            Rule {
                id: 65,
                scope: Scope::Career,
                stat: 14,
                threshold: 10,
                cash: 0,
                xp: 0,
                mode: Mode::Any,
            },
        ]);
        let mut career = Career::default();
        career.totals.insert(14, 6);
        let earned = catalog.evaluate(4, &career, [(14, 5)].into());
        assert_eq!(earned.ribbons, [33]);
        assert_eq!(earned.medals, [65]);
        assert_eq!(earned.cash, 25);
        assert_eq!(earned.xp, 5);
        let messages = earned.messages();
        assert_eq!(&messages[0][..2], &[2, 0x5d]);
        assert_eq!(&messages[1][..2], &[2, 0x5e]);
        assert_eq!(&messages[0][10..14], &2u32.to_be_bytes());
        assert_eq!(&messages[1][14..18], &2u32.to_be_bytes());
        career.medals.push(65);
        assert!(
            catalog
                .evaluate(4, &career, [(14, 5)].into())
                .medals
                .is_empty()
        );
    }

    #[test]
    fn mode_filters_and_terminal_faction_credit() {
        assert!(Catalog::read(b"{}").is_err());
        let catalog = Catalog(vec![
            Rule {
                id: 12,
                scope: Scope::Match,
                stat: 134,
                threshold: 7,
                cash: 100,
                xp: 5,
                mode: Mode::Escalation,
            },
            Rule {
                id: 13,
                scope: Scope::Match,
                stat: 130,
                threshold: 2,
                cash: 100,
                xp: 5,
                mode: Mode::Interdiction,
            },
            Rule {
                id: 14,
                scope: Scope::Match,
                stat: 14,
                threshold: 3,
                cash: 100,
                xp: 5,
                mode: Mode::Any,
            },
            Rule {
                id: 15,
                scope: Scope::Career,
                stat: 19,
                threshold: 5,
                cash: 0,
                xp: 0,
                mode: Mode::Any,
            },
        ]);
        let mut career = Career::default();
        career.totals.insert(19, 3);
        for game in [0, 1, 2, 4, 5] {
            let result = catalog.evaluate(
                game,
                &career,
                [(134, 1), (137, 1), (130, 2), (14, 3), (19, 3)].into(),
            );
            assert_eq!(
                result.ribbons,
                match game {
                    4 => vec![12, 14],
                    5 => vec![13, 14],
                    _ => vec![14],
                }
            );
            assert!(result.medals.is_empty());
        }
        assert!(
            catalog
                .evaluate(4, &career, [(134, 1), (14, 2)].into())
                .ribbons
                .is_empty()
        );
    }

    #[test]
    fn only_the_acknowledged_owner_gets_masks_before_complete() {
        use crate::{
            progression::{RewardKind, RewardRecipient},
            protocol_v212::{OptIn, first_match::CharacterStats, live::LiveConfig},
            spawn_progression::{engine, reserve},
            *,
        };
        let mut e = engine();
        let opt = OptIn::from_value(Some("1")).unwrap();
        e.enable_protocol_1793(
            opt,
            LiveConfig::default().with_hold(Some("off"), None).unwrap(),
        );
        let configure = Request::ConfigureMatch {
            v: BRIDGE_VERSION,
            request_id: "test-config".into(),
            minimum_players: 1,
            minimum_players_per_team: [0; 2].into(),
            maximum_players: 8,
            application_id: 20231,
            protocol: Some(1793),
        };
        assert!(e.handle(configure, Duration::ZERO, 1).ok);
        reserve(&mut e, 0);
        let actor = e.active.as_mut().unwrap();
        actor.reservation.character.account_id = Some("synthetic".into());
        actor.award_career = Some(Career::default());
        actor.reward_statistics.insert(10, 3);
        let actor = e.active.as_ref().unwrap();
        let owner = RewardRecipient::from_active(actor).unwrap();
        let end = match_flow::Outcome {
            winner: 0,
            major: true,
            deadline: Duration::ZERO,
            finalized: false,
        };
        let earlier = [owner.event("objective".into(), RewardKind::PrimaryObjectiveCompleted, 1)];
        let result = |engine: &Engine<Vec<u8>>| {
            engine.match_result_reward(
                engine.active.as_ref().unwrap(),
                &owner,
                &end,
                &engine.award_credits(&earlier),
                std::iter::empty(),
            )
        };
        let advertises_awards = |engine: &Engine<Vec<u8>>| {
            engine
                .discovery_response("hello".into())
                .capabilities
                .iter()
                .any(|c| c == "v212_awards_v1")
        };
        assert!(!advertises_awards(&e));
        assert!(result(&e).awards.is_none());
        e.award_catalog = Some(Catalog(vec![
            Rule {
                id: 3,
                scope: Scope::Match,
                stat: 14,
                threshold: 2,
                cash: 150,
                xp: 5,
                mode: Mode::Any,
            },
            Rule {
                id: 5,
                scope: Scope::Career,
                stat: 45,
                threshold: 1,
                cash: 0,
                xp: 0,
                mode: Mode::Any,
            },
        ]));
        assert!(advertises_awards(&e));
        let dialect = e.v212.take().unwrap();
        assert!(result(&e).awards.is_none());
        e.v212 = Some(dialect);
        let reward = result(&e);
        let request = serde_json::json!({"op":"progression_committed","v":BRIDGE_VERSION,"request_id":"award-ack",
            "reservation_id":reward.reservation_id,"world_id":reward.world_id,"player_id":reward.player_id,
            "reward_id":reward.reward_id,"progression":{"experience":30,"level":1,"skill_points":0},
            "match_experience":30});
        e.commit_rewards(vec![reward]);
        assert!(e.settled_awards.is_empty());
        let ack = |e: &mut Engine<Vec<u8>>| {
            e.acknowledge_progression(
                serde_json::from_value(request.clone()).unwrap(),
                Duration::ZERO,
                1,
            )
            .unwrap()
        };
        ack(&mut e);
        // The five XP paid for a ribbon must not also appear as victory XP.
        assert_eq!(
            e.active.as_ref().unwrap().reward_statistics.get(&4),
            Some(&25)
        );
        let send = |engine: &mut Engine<Vec<u8>>, player: u16| {
            let mut response = Response::success("test".into());
            for payload_hex in [format!("0204{player:04x}01021e"), "0205".into()] {
                response.messages.push(OutboundMessage {
                    reservation_id: format!("synthetic-reservation-{player:04}"),
                    world_id: 1,
                    player_id: player,
                    plugin_id: 1,
                    payload_hex,
                });
            }
            engine.v212_outbound(dialect, &mut response, Duration::ZERO, 1);
            response
                .messages
                .into_iter()
                .map(|m| protocol::decode_hex(&m.payload_hex))
                .collect::<Vec<_>>()
        };
        assert_eq!(send(&mut e, 1).len(), 3);
        let messages = send(&mut e, 0);
        assert_eq!(messages.len(), 5);
        let sheet = CharacterStats::decode(opt, &messages[1]).unwrap();
        assert!(sheet.unnamed_trailing_flag);
        assert!(sheet.stats.contains(&protocol::StatValue {
            stat: 13,
            value: 150
        }));
        assert!(
            sheet
                .stats
                .contains(&protocol::StatValue { stat: 6, value: 1 })
        );
        assert_eq!(&messages[2][..2], &[2, 0x5d]);
        assert_eq!(&messages[3][..2], &[2, 0x5e]);
        assert_eq!(messages[4], [2, 0x16]);
        ack(&mut e);
        assert_eq!(send(&mut e, 0).len(), 3);
    }
}
