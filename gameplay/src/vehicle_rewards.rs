//! Stage one hull award on entry to critical damage or immediate death, before occupant deaths.
//! The enclosing character transaction owns rollback and outbox installation.
use crate::{Engine, frago, progression, replication::CharacterPosition};
use serde_json::{Value, json};
use std::{io::Write, time::Duration};

// The worker's intermediate key, mapped to native 22 on protocol 1793.
pub(crate) const DESTROYED_STAT: u8 = 18;

pub(crate) struct Destruction {
    pub object: u32,
    pub life: u64,
    pub team: u8,
    pub attacker: u32,
    pub position: CharacterPosition,
}

impl<W: Write> Engine<W> {
    /// Damage replication remembers only a character slot. If it is reused
    /// before the next simulation update, preserve the wire but retire the XP claim.
    pub(crate) fn retire_vehicle_attacker(&mut self, player: u16) {
        if self.v212.is_none() {
            return;
        }
        let attacker = 0x0380_0000 | u32::from(player);
        if let Some(ground) = &mut self.ground_runtime {
            ground.retire_attacker(attacker);
        }
        if let Some(fleet) = self
            .domination_gameplay
            .as_mut()
            .and_then(|d| d.state.helo.as_mut())
        {
            for carrier in &mut fleet.carriers {
                if carrier.damage.wire.last_attacker == attacker {
                    carrier.damage.attacker_retired = true;
                }
            }
        }
    }

    pub(crate) fn stage_vehicle_destroyed(
        &mut self,
        loss: Destruction,
        now: Duration,
        frame: frago::Frame<'_>,
        audit: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        if self.v212.is_none()
            || !self.match_started
            || self.match_terminal.is_some()
            || !self.round_combat_allowed(now)
            || loss.team > 1
        {
            return Ok(());
        }
        let Some(actor) = self.active.iter().chain(self.peers.values()).find(|a| {
            loss.attacker == 0x0380_0000 | u32::from(a.reservation.player)
                && a.team() != loss.team
                && a.claimed.is_some()
                && a.entered_game
                && a.reservation.character.vehicle_destroyed_rewards_enabled == Some(true)
        }) else {
            return Ok(());
        };
        let Some(owner) = progression::RewardRecipient::from_active(actor) else {
            return Ok(());
        };
        // RewardRecipient scopes the identity to this match. A new hull in
        // the same slot can score again even for the same shooter.
        let mut reward = self.frago_combat_reward(
            owner.event(
                format!("vehicle-{:08x}-{}", loss.object, loss.life),
                progression::RewardKind::EnemyVehicleDestroyed,
                1,
            ),
            actor,
            Some(frago::point(loss.position)),
            frame,
        );
        reward.reward_id.insert_str(0, "vehicle-destroyed-");
        progression::check_rewards(std::slice::from_ref(&reward))?;
        audit.push(
            json!({"op":"vehicle_destroyed_reward","vehicle":loss.object,
            "player":reward.player_id,"reward_id":reward.reward_id,"frago":reward.frago}),
        );
        self.commit_rewards(vec![reward]);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn enable(actor: &mut crate::Active, mode: i8) {
    let player = actor.reservation.player;
    actor
        .reservation
        .character
        .vehicle_destroyed_rewards_enabled = Some(true);
    actor.reservation.character.character_id = Some(u32::from(player) + 1);
    actor.reservation.character.account_id = Some(format!("synthetic-vehicle-{player}"));
    actor.claimed = Some(crate::Claimed {
        wire: Vec::new(),
        np_identity: [0; 36],
        game_info: crate::protocol::GameInfo {
            client_index: player,
            level_name: "synthetic".into(),
            start_time_ms: 0,
            attacking_faction: 0,
            defending_faction: 1,
            maximum_points: [1000, 1000],
            current_points: [1000, 1000],
            game_type: mode,
        },
    });
}

#[test]
fn vehicle_destroyed_xp_negotiates_before_world_selection() {
    let mut engine = crate::human_kill_reward_tests::fixture();
    let advertised = |e: &Engine<Vec<u8>>| {
        e.discovery_response("synthetic-hello".into())
            .capabilities
            .iter()
            .any(|c| c == "vehicle_destroyed_rewards_v1")
    };
    assert!(!advertised(&engine));
    engine.enable_protocol_1793(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        Default::default(),
    );
    assert!(advertised(&engine));
}
