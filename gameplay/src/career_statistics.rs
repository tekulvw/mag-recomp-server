//! Absolute checkpoints have their own retry queue behind XP.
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    weapons: BTreeMap<u16, [i32; 3]>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tracking {
    pub streak: i32,
    clock: Option<Duration>,
    next: Option<Duration>,
    pub weapons: BTreeMap<u16, [i32; 3]>,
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
    tracking: &Tracking,
) -> Option<RewardEvent> {
    let mut values: BTreeMap<_, _> = stats
        .iter()
        .filter(|(_, value)| **value > 0)
        .filter_map(|(&stat, &value)| Some((stat_to_v212(stat)?, value)))
        .collect();
    if xp > 0 {
        values.insert(2, xp.min(i32::MAX as u32) as i32);
    }
    let sheet = Sheet {
        mode,
        values,
        weapons: tracking.weapons.clone(),
    };
    if (sheet.values.is_empty() && sheet.weapons.is_empty())
        || tracking.last.as_ref() == Some(&sheet)
    {
        return None;
    }
    let mut event = owner.event(
        format!(
            "career-{}-{}-{}",
            owner.reservation_id,
            mode,
            serde_json::to_string(&sheet).expect("integer statistic keys")
        ),
        RewardKind::CareerStatistics,
        1,
    );
    event.reward_id.insert_str(0, "career-");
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

    fn play_time_due(&self, now: Duration, flush: bool) -> Option<(Duration, i32)> {
        let start = self.career.clock?;
        let seconds = now.saturating_sub(start).as_secs();
        if seconds == 0 || (!flush && seconds < 60) {
            return None;
        }
        let previous = self.reward_statistics.get(&82).copied().unwrap_or_default();
        let total = previous.saturating_add(seconds.min(i32::MAX as u64) as i32);
        Some((start + Duration::from_secs(seconds), total))
    }

    fn play_time(&mut self, now: Duration, flush: bool) {
        if !self.entered_game {
            return;
        }
        self.career.clock.get_or_insert(now);
        if let Some((through, total)) = self.play_time_due(now, flush) {
            self.reward_statistics.insert(82, total);
            self.career.clock = Some(through);
        }
    }

    fn result(
        &self,
        mode: i8,
        end: &Outcome,
        role: HeldLeadershipRole,
        now: Duration,
    ) -> BTreeMap<u8, i32> {
        let mut stats = BTreeMap::new();
        if !self.entered_game {
            return stats;
        }
        if let Some((_, total)) = self.play_time_due(now, true) {
            stats.insert(82, total);
        }
        if self.claimed.is_none() {
            return stats;
        }
        let team = self.team();
        let lost = u8::from(team != end.winner);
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
        stats
    }

    fn enqueue(&mut self, mode: i8, queue: &mut crate::reward_outbox::Backlog) {
        if let Some(event) = self.checkpoint(mode) {
            self.career.last = Some(queue.queue_statistics(event).clone());
        }
    }

    fn checkpoint(&self, mode: i8) -> Option<RewardEvent> {
        snapshot(
            &RewardRecipient::from_active(self)?,
            mode,
            &self.reward_statistics,
            self.match_experience,
            &self.career,
        )
    }
}

impl crate::reward_outbox::Backlog {
    pub(crate) fn queue_statistics(&mut self, event: RewardEvent) -> &Sheet {
        let key = (event.match_id.clone(), event.character_id);
        let current = self.sheets.entry(key).insert_entry(event);
        current
            .into_mut()
            .statistics
            .as_ref()
            .expect("career sheet")
    }
}

impl<W: Write> Engine<W> {
    /// Worker startup policy. The lobby independently opts in each character.
    pub fn configure_career_statistics(&mut self, value: Option<&str>) -> Result<(), &'static str> {
        self.career_statistics_enabled = match value {
            None | Some("0") => false,
            Some("1") if self.v212_enabled.is_some() => true,
            Some("1") => {
                return Err("MAG_CAREER_STATISTICS_212 requires MAG_GAMEPLAY_PROTOCOL_1793=1");
            }
            _ => return Err("MAG_CAREER_STATISTICS_212 must be 0 or 1"),
        };
        Ok(())
    }

    pub(crate) fn career_available(&self) -> bool {
        self.career_statistics_enabled
            && (!self.match_configured
                || (self.v212.is_some()
                    && matches!(
                        game_type_to_v212(self.match_profile().game_type),
                        Some(0..=4)
                    )))
    }

    pub(crate) fn checkpoint_statistics(&mut self, now: Duration) {
        if self.v212.is_none() {
            return;
        }
        let Some(mode) = game_type_to_v212(self.match_profile().game_type) else {
            return;
        };
        const INTERVAL: Duration = Duration::from_secs(60);
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.career_enabled())
        {
            if self.match_started && self.match_terminal.is_none() {
                actor.play_time(now, false);
            }
            let due = actor.career.next.get_or_insert(now + INTERVAL);
            if now >= *due {
                *due = now + INTERVAL;
                actor.enqueue(mode, &mut self.reward_backlog);
            }
        }
    }

    /// Absolute engine keys for this outcome. Awards can overlay these on the
    /// actor's counters before recording, without changing a failed round.
    pub(crate) fn career_result_counters(
        &self,
        actor: &Active,
        end: &Outcome,
        now: Duration,
    ) -> BTreeMap<u8, i32> {
        if self.v212.is_some()
            && actor.career_enabled()
            && let Some(mode @ 0..=4) = game_type_to_v212(self.match_profile().game_type)
        {
            return actor.result(mode, end, self.current_held_role(actor), now);
        }
        BTreeMap::new()
    }

    pub(crate) fn result_statistics(&mut self, now: Duration, end: &Outcome) {
        if self.v212.is_none() {
            return;
        }
        let Some(mode @ 0..=4) = game_type_to_v212(self.match_profile().game_type) else {
            return;
        };
        let updates: BTreeMap<_, _> = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|a| a.career_enabled())
            .map(|a| {
                (
                    a.reservation.player,
                    self.career_result_counters(a, end, now),
                )
            })
            .collect();
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| a.career_enabled())
        {
            actor.career.clock = None;
            actor
                .reward_statistics
                .extend(&updates[&actor.reservation.player]);
            actor.enqueue(mode, &mut self.reward_backlog);
        }
    }

    pub(crate) fn departing_statistics(&mut self, actor: &mut Active, now: Duration) {
        if self.v212.is_none() || !actor.career_enabled() {
            return;
        }
        if self.match_started && self.match_terminal.is_none() {
            actor.play_time(now, true);
        }
        if let Some(mode) = game_type_to_v212(self.match_profile().game_type) {
            actor.enqueue(mode, &mut self.reward_backlog);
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
        &participation.career,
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
    fn career_discovery_omits_sheets_and_polls_rotate_past_a_full_failed_batch() {
        use std::time::Duration;
        let mut e = fixture();
        e.v212 = Some(Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default(),
        ));
        let mut owner = super::RewardRecipient::from_active(e.active.as_ref().unwrap()).unwrap();
        for id in 1..=33 {
            owner.character_id = id;
            let event =
                super::snapshot(&owner, 0, &Default::default(), id, &Default::default()).unwrap();
            e.reward_backlog.queue_statistics(event);
        }
        let mut poll = |line: &[u8]| {
            let reply = e.handle(crate::parse_request(line).unwrap(), Duration::ZERO, 1);
            assert!(reply.ok);
            reply
        };
        let discovery = poll(br#"{"v":2,"op":"hello","request_id":"synthetic-poll"}"#);
        assert!(discovery.rewards.is_empty());
        let enabled =
            br#"{"v":2,"op":"hello","request_id":"synthetic-poll","career_statistics":true}"#;
        let first = poll(enabled);
        assert_eq!(first.rewards.len(), 32);
        assert_eq!(first.rewards[0].character_id, 1);
        let second = poll(enabled);
        assert_eq!(second.rewards[0].character_id, 33);
        assert_eq!(e.reward_backlog.sheets.len(), 33);
        assert!(
            e.describe_worker("discovery".into(), false, true)
                .rewards
                .is_empty()
        );
        assert!(
            e.describe_worker("legacy".into(), true, false)
                .rewards
                .is_empty()
        );
        assert_eq!(
            e.describe_worker("poll".into(), true, true).rewards[0].character_id,
            32
        );
    }

    #[test]
    fn career_large_sheets_share_a_bounded_legacy_reply_and_keep_rotating() {
        let mut e = fixture();
        e.v212 = Some(Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default(),
        ));
        let mut owner = super::RewardRecipient::from_active(e.active.as_ref().unwrap()).unwrap();
        let tracking = super::Tracking {
            weapons: (0..128).map(|id| (id, [i32::MAX; 3])).collect(),
            ..Default::default()
        };
        for id in 1..=32 {
            owner.character_id = id;
            e.reward_backlog.queue_statistics(
                super::snapshot(&owner, 0, &Default::default(), id, &tracking).unwrap(),
            );
        }
        let within_budget = |events: &[super::RewardEvent]| {
            assert!(!events.is_empty());
            assert!(serde_json::to_vec(events).unwrap().len() <= 32 * 1024);
        };
        within_budget(&e.offered_rewards(std::time::Duration::ZERO));
        let first = e.describe_worker("poll".into(), true, true);
        within_budget(&first.rewards);
        assert_eq!(
            serde_json::to_value(&first).unwrap()["more_statistics"],
            true
        );
        let next = e.describe_worker("poll".into(), true, true);
        within_budget(&next.rewards);
        assert_eq!(
            next.rewards[0].character_id,
            first.rewards.last().unwrap().character_id + 1
        );
        let mut frame = crate::Response::success("frame".into());
        frame.messages = (0..128)
            .map(|i| crate::OutboundMessage {
                reservation_id: "r".repeat(64),
                world_id: u32::MAX,
                player_id: u16::MAX,
                plugin_id: u8::MAX,
                payload_hex: "ab".repeat(if i < 64 { 188 } else { 187 }),
            })
            .collect();
        frame.rewards = first.rewards;
        assert!(serde_json::to_vec(&frame).unwrap().len() < 131_072);
        assert_eq!(e.reward_backlog.sheets.len(), 32);
        assert_eq!(
            e.with_per_recipient_reply_budget()
                .describe_worker("poll".into(), true, true)
                .rewards
                .len(),
            32
        );
    }

    #[test]
    fn career_minute_checkpoints_coalesce_during_two_minute_stall() {
        use std::time::Duration;
        let mut e = fixture();
        e.v212 = Some(Dialect::new(
            OptIn::from_value(Some("1")).unwrap(),
            LiveConfig::default(),
        ));
        e.active
            .as_mut()
            .unwrap()
            .reservation
            .character
            .career_statistics = Some(true);
        e.checkpoint_statistics(Duration::ZERO);
        let mut seen = std::collections::BTreeSet::new();
        let owner = super::RewardRecipient::from_active(e.active.as_ref().unwrap()).unwrap();
        for second in 1..=600 {
            e.active
                .as_mut()
                .unwrap()
                .reward_statistics
                .insert(10, second);
            let now = Duration::from_secs(second as u64);
            let event = owner.event(format!("kill-{second}"), super::RewardKind::EnemyKilled, 1);
            e.commit_rewards(vec![event.clone()]);
            assert_eq!(e.pending_reward_batch()[0].reward_id, event.reward_id);
            e.acknowledge_progression(
                crate::Request::ProgressionCommitted {
                    v: 2,
                    request_id: "synthetic-request".into(),
                    reservation_id: event.reservation_id,
                    world_id: event.world_id,
                    player_id: event.player_id,
                    reward_id: event.reward_id,
                    progression: Default::default(),
                    match_experience: second as u32,
                    leadership: None,
                    match_leadership_points: None,
                    match_frago_points: None,
                },
                now,
                1,
            )
            .unwrap();
            e.checkpoint_statistics(now);
            let batch = e.pending_reward_batch();
            assert!(batch.len() <= 1);
            if let Some(reward) = batch.first() {
                seen.insert(reward.reward_id.clone());
            }
            if second == 120 {
                assert_eq!(batch[0].statistics.as_ref().unwrap().values[&14], 120);
            }
        }
        assert_eq!(seen.len(), 10);
        assert_eq!(e.offered_rewards(Duration::from_secs(600)).len(), 1);
        assert!(e.offered_rewards(Duration::from_millis(600050)).is_empty());
        assert_eq!(e.offered_rewards(Duration::from_secs(601)).len(), 1);
        assert!(e.pending_rewards.is_empty());
        crate::reward_outbox::tests::stall(&mut e, crate::reward_outbox::MAX_PENDING_REWARDS);
        assert!(
            e.pending_reward_batch()
                .iter()
                .all(|r| r.statistics.is_none())
        );
        let mut actor = e.active.take().unwrap();
        actor.reward_statistics.insert(83, 1);
        e.departing_statistics(&mut actor, Duration::from_secs(601));
        e.pending_rewards.clear();
        e.reward_order.clear();
        assert_eq!(
            e.pending_reward_batch()[0]
                .statistics
                .as_ref()
                .unwrap()
                .values[&89],
            1
        );
    }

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
            e.checkpoint_statistics(std::time::Duration::from_secs(61));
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
        assert_eq!(
            a.career.weapons.values().copied().collect::<Vec<_>>(),
            [[1, 0, 1]]
        );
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
                    let counters = a.result(
                        mode,
                        &end,
                        super::HeldLeadershipRole::SquadLeader,
                        Default::default(),
                    );
                    a.reward_statistics.extend(counters);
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
