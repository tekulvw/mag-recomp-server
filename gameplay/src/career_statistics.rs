//! Absolute match checkpoints ride the same owner-fenced outbox as XP.
//! Keys in Active are engine keys. Convert exactly once, at the bridge.
use crate::{
    Active, Engine,
    leadership_passives::HeldLeadershipRole,
    match_flow::Outcome,
    progression::{RewardEvent, RewardKind, RewardRecipient},
    protocol_v212::live::{game_type_to_v212, stat_to_v212},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, time::Duration};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    mode: i8,
    values: BTreeMap<u8, i32>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tracking {
    pub streak: i32,
    clock: Option<Duration>,
    last: Option<Sheet>,
}

impl Tracking {
    pub(crate) fn rejoin(mut self) -> Self {
        self.clock = None;
        self.streak = 0;
        self
    }
}

fn snapshot(
    owner: &RewardRecipient,
    mode: i8,
    stats: &BTreeMap<u8, i32>,
    xp: u32,
    last: &mut Option<Sheet>,
) -> Option<RewardEvent> {
    // The world ticks at 20 Hz. Avoid allocating or hashing another row
    // when the last checkpoint already covers every monotonic value.
    if let Some(previous) = last.as_ref()
        && previous.mode == mode
        && previous.values.get(&2).copied().unwrap_or_default() == xp as i32
        && stats.iter().all(|(&id, &value)| {
            value == 0
                || stat_to_v212(id).is_none_or(|key| previous.values.get(&key) == Some(&value))
        })
    {
        return None;
    }
    let mut values: BTreeMap<_, _> = stats
        .iter()
        .filter(|(_, value)| **value > 0)
        .filter_map(|(&stat, &value)| Some((stat_to_v212(stat)?, value)))
        .collect();
    if xp > 0 {
        values.insert(2, xp.min(i32::MAX as u32) as i32);
    }
    let sheet = Sheet { mode, values };
    if sheet.values.is_empty() || last.as_ref() == Some(&sheet) {
        return None;
    }
    let mut event = owner.event(
        format!(
            "career-{}-{}-{}",
            owner.reservation_id,
            mode,
            serde_json::to_string(&sheet.values).expect("integer statistic keys")
        ),
        RewardKind::CareerStatistics,
        1,
    );
    *last = Some(sheet.clone());
    event.statistics = Some(sheet);
    Some(event)
}

impl Active {
    pub(crate) fn career_enabled(&self) -> bool {
        self.reservation.character.career_statistics == Some(true)
    }

    pub(crate) fn vehicle_restored(&mut self) {
        if self.career_enabled() {
            let total = self.reward_statistics.entry(36).or_default();
            *total = total.saturating_add(1);
        }
    }

    fn play_time(&mut self, now: Duration, flush: bool) {
        if !self.entered_game {
            return;
        }
        let start = self.career.clock.get_or_insert(now);
        let seconds = now.saturating_sub(*start).as_secs();
        if seconds > 0 && (flush || seconds >= 30) {
            let total = self.reward_statistics.entry(82).or_default();
            *total = total.saturating_add(seconds.min(i32::MAX as u64) as i32);
            *start += Duration::from_secs(seconds);
        }
    }

    fn result(&mut self, mode: i8, end: &Outcome, role: HeldLeadershipRole) {
        if !self.entered_game || self.claimed.is_none() {
            return;
        }
        let team = self.team();
        let lost = u8::from(team != end.winner);
        let stats = &mut self.reward_statistics;
        stats.insert(83, 1);
        stats.insert(88 + 2 * lost + u8::from(!end.major), 1);
        if matches!(mode, 0 | 2 | 4) {
            stats.insert(84 + team + 2 * lost, 1);
        }
        if let Some(start) = match role {
            HeldLeadershipRole::SquadLeader => Some(92),
            HeldLeadershipRole::PlatoonLeader => Some(94),
            HeldLeadershipRole::OfficerInCharge => Some(96),
            HeldLeadershipRole::None => None,
        } {
            stats.insert(start + lost, 1);
        }
    }

    fn checkpoint(&mut self, mode: i8) -> Option<RewardEvent> {
        snapshot(
            &RewardRecipient::from_active(self)?,
            mode,
            &self.reward_statistics,
            self.match_experience,
            &mut self.career.last,
        )
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn checkpoint_statistics(&mut self, now: Duration) {
        if self.v212.is_none() {
            return;
        }
        let Some(mode) = game_type_to_v212(self.match_profile().game_type) else {
            return;
        };
        let mut events = Vec::new();
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.career_enabled())
        {
            if self.match_started && self.match_terminal.is_none() {
                actor.play_time(now, false);
            }
            if let Some(event) = actor.checkpoint(mode) {
                events.push(event);
            }
        }
        self.commit_rewards(events);
    }

    pub(crate) fn result_statistics(&mut self, now: Duration, end: &Outcome) {
        if self.v212.is_none() {
            return;
        }
        let Some(mode) = game_type_to_v212(self.match_profile().game_type) else {
            return;
        };
        let roles: BTreeMap<_, _> = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|a| a.career_enabled())
            .map(|a| (a.reservation.player, self.current_held_role(a)))
            .collect();
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.career_enabled())
        {
            actor.play_time(now, true);
            actor.result(mode, end, roles[&actor.reservation.player]);
        }
    }

    pub(crate) fn departing_statistics(&mut self, actor: &mut Active, now: Duration) {
        if self.v212.is_none() || !actor.career_enabled() {
            return;
        }
        if self.match_started && self.match_terminal.is_none() {
            actor.play_time(now, true);
        }
        if let Some(mode) = game_type_to_v212(self.match_profile().game_type)
            && let Some(event) = actor.checkpoint(mode)
        {
            self.commit_rewards(vec![event]);
        }
    }
}

// A reward can settle after release or rollover. Only the original cohort
// may publish the acknowledged points or objective counts.
pub(crate) fn settled(
    pending: &RewardEvent,
    participation: &crate::progression::RoundParticipation,
) -> Option<RewardEvent> {
    let mode = participation.career_mode?;
    let owner = RewardRecipient {
        match_id: pending.match_id.clone(),
        reservation_id: pending.reservation_id.clone(),
        world_id: pending.world_id,
        player_id: pending.player_id,
        account_id: pending.account_id.clone(),
        character_id: pending.character_id,
    };
    snapshot(
        &owner,
        mode,
        &participation.statistics,
        participation.match_experience,
        &mut participation.career.last.clone(),
    )
}
#[cfg(test)]
mod tests {
    use crate::{
        human_kill_reward_tests::{fixture, hit},
        protocol_v212::{
            OptIn,
            live::{Dialect, LiveConfig},
        },
    };

    #[test]
    fn career_statistics_needs_both_1793_and_admission_and_counts_victim_without_xp() {
        for (retail, enabled) in [(false, true), (true, false), (true, true)] {
            let mut e = fixture();
            if retail {
                e.v212 = Some(Dialect::new(
                    OptIn::from_value(Some("1")).unwrap(),
                    LiveConfig::default(),
                ));
            }
            for a in e.active.iter_mut().chain(e.peers.values_mut()) {
                a.reservation.character.career_statistics = Some(enabled);
            }
            hit(&mut e, 10, 1000).unwrap();
            e.checkpoint_statistics(std::time::Duration::from_secs(1));
            e.checkpoint_statistics(std::time::Duration::from_secs(1));
            let batch = e.pending_reward_batch();
            let stats: Vec<_> = batch.iter().filter_map(|r| r.statistics.as_ref()).collect();
            if retail && enabled {
                assert_eq!(stats.len(), 2);
                assert!(
                    stats
                        .iter()
                        .any(|s| s.values.get(&14) == Some(&1) && s.values.get(&19) == Some(&1))
                );
                assert!(stats.iter().any(|s| s.values.get(&16) == Some(&1)));
            } else {
                assert!(stats.is_empty());
            }
        }
    }

    #[test]
    fn qualified_firearm_is_counted_once_and_included_on_1793_results() {
        use crate::human_kill_reward_tests::{PrimaryAttachment, attachment_hit_fixture};
        let mut e = attachment_hit_fixture(
            &[],
            PrimaryAttachment::Compatible,
            "kWepCategoryAssaultRifle",
        );
        let opt = OptIn::from_value(Some("1")).unwrap();
        let dialect = Dialect::new(opt, LiveConfig::default());
        e.v212 = Some(dialect);
        e.active
            .as_mut()
            .unwrap()
            .reservation
            .character
            .career_statistics = Some(true);
        e.peers.values_mut().next().unwrap().life = crate::CharacterLife::Alive {
            generation: 4,
            health_quarter_points: 120,
        };
        hit(&mut e, 55, 1000).unwrap();
        let a = e.active.as_ref().unwrap();
        assert_eq!(a.reward_statistics.get(&65), Some(&1));
        let row = crate::protocol::StatUpdate {
            character_index: a.reservation.player,
            stats: a
                .reward_statistics
                .iter()
                .map(|(&stat, &value)| crate::protocol::StatValue { stat, value })
                .collect(),
        }
        .encode_with_profile(a.wire_profile)
        .unwrap();
        let sheet = crate::protocol_v212::first_match::CharacterStats::decode(
            opt,
            &dialect.final_sheet(&row).messages[0],
        )
        .unwrap();
        assert!(sheet.stats.iter().any(|v| v.stat == 71 && v.value == 1));
    }

    #[test]
    fn leaving_flushes_time_and_duplicate_ack_never_replaces_xp() {
        use std::time::Duration;
        let mut e = fixture();
        e.v212 = Some(Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default(),
        ));
        e.match_started = true;
        let mut a = e.active.take().unwrap();
        a.reservation.character.career_statistics = Some(true);
        a.play_time(Duration::from_secs(1), false);
        a.match_experience = 55;
        e.remember_round_participant(&mut a, Duration::from_secs(17));
        let event = e.pending_reward_batch().pop().unwrap();
        let sheet = event.statistics.as_ref().unwrap();
        assert_eq!(sheet.values[&88], 16);
        assert_eq!(sheet.values[&2], 55);
        for _ in 0..2 {
            let ack = crate::Request::ProgressionCommitted {
                v: 2,
                request_id: "synthetic-request".into(),
                reservation_id: event.reservation_id.clone(),
                world_id: event.world_id,
                player_id: event.player_id,
                reward_id: event.reward_id.clone(),
                progression: Default::default(),
                match_experience: 0,
                leadership: None,
                match_leadership_points: None,
                match_frago_points: None,
            };
            assert!(
                e.acknowledge_progression(ack, Duration::from_secs(18), 1)
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(
            e.round_participants
                .values()
                .next()
                .unwrap()
                .match_experience,
            55
        );
        assert!(e.pending_reward_batch().is_empty());
    }

    #[test]
    fn healing_receipts_after_last_release_still_count_for_the_old_match() {
        use crate::progression::{RewardKind, RewardRecipient};
        use std::time::Duration;
        let mut e = fixture();
        e.v212 = Some(Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default(),
        ));
        let mut a = e.active.take().unwrap();
        a.reservation.character.career_statistics = Some(true);
        let recipient = RewardRecipient::from_active(&a).unwrap();
        for n in 1..=2 {
            e.commit_rewards(vec![recipient.event(
                format!("heal-{n}"),
                RewardKind::TeammateHealed,
                n,
            )]);
        }
        e.peers.clear();
        e.remember_round_participant(&mut a, Duration::ZERO);
        e.reset_empty_gameplay_world();
        assert!(e.round_participants.is_empty());
        for event in e.pending_reward_batch() {
            let ack = crate::Request::ProgressionCommitted {
                v: 2,
                request_id: "synthetic-request".into(),
                reservation_id: event.reservation_id,
                world_id: event.world_id,
                player_id: event.player_id,
                reward_id: event.reward_id,
                progression: Default::default(),
                match_experience: 0,
                leadership: None,
                match_leadership_points: None,
                match_frago_points: None,
            };
            e.acknowledge_progression(ack, Duration::ZERO, 1).unwrap();
        }
        assert!(e.reward_backlog.detached.is_empty());
        let last = e.pending_reward_batch().pop().unwrap();
        assert_eq!(last.match_id, recipient.match_id);
        assert_eq!(last.statistics.unwrap().values[&38], 3);
    }

    #[test]
    fn result_rows_for_all_five_modes_are_absolute_and_have_no_invented_sides() {
        use crate::{Claimed, match_flow::Outcome, protocol};
        for mode in 0..=4 {
            for won in [true, false] {
                let mut e = fixture();
                let a = e.active.as_mut().unwrap();
                a.claimed = Some(Claimed {
                    wire: Vec::new(),
                    np_identity: [0; 36],
                    game_info: protocol::GameInfo {
                        client_index: a.reservation.player,
                        level_name: "synthetic_arena".into(),
                        start_time_ms: 0,
                        attacking_faction: 0,
                        defending_faction: 1,
                        maximum_points: [100; 2],
                        current_points: [100; 2],
                        game_type: 0,
                    },
                });
                let end = Outcome {
                    winner: if won { a.team() } else { 1 - a.team() },
                    major: won,
                    deadline: Default::default(),
                    finalized: false,
                };
                for _ in 0..2 {
                    a.result(mode, &end, super::HeldLeadershipRole::SquadLeader);
                }
                let event = a.checkpoint(mode).unwrap();
                let sheet = event.statistics.unwrap();
                assert_eq!(sheet.mode, mode);
                assert_eq!(sheet.values[&89], 1);
                assert_eq!(sheet.values[&if won { 94 } else { 97 }], 1);
                assert_eq!(sheet.values[&if won { 98 } else { 99 }], 1);
                assert_eq!(
                    sheet.values.range(90..=93).count(),
                    usize::from(matches!(mode, 0 | 2 | 4))
                );
            }
        }
    }
}
