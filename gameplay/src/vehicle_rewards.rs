//! Settlement belongs to the recorded death transition, including critical decay.
use crate::*;

pub(crate) const CAPABILITY: &str = "vehicle_destroyed_rewards_v1";

pub(crate) struct Destruction {
    pub object: u32,
    pub team: u8,
    pub position: replication::CharacterPosition,
    pub attacker: u32,
    pub allocation: Option<u64>,
}

impl<W: Write> Engine<W> {
    fn vehicle_attacker(&self, attacker: u32) -> Option<&Active> {
        self.active
            .iter()
            .chain(self.peers.values())
            .find(|actor| attacker == (0x0380_0000 | u32::from(actor.reservation.player)))
    }

    pub(crate) fn vehicle_attacker_allocation(&self, attacker: u32) -> Option<u64> {
        self.vehicle_attacker(attacker)
            .map(|a| a.allocation_sequence)
    }

    pub(crate) fn stage_vehicle_reward(
        &mut self,
        death: Destruction,
        frame: frago::Frame<'_>,
        // Domination detaches its world during the callback.
        assignments: Option<&[Option<domination_gameplay_effects::OwnedAssignment>]>,
        audit: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        let Some(actor) = self.vehicle_attacker(death.attacker) else {
            return Ok(());
        };
        let character = &actor.reservation.character;
        if death.allocation != Some(actor.allocation_sequence)
            || actor.team() == death.team
            || actor.wire_profile.application_id() != 20231
            || character.vehicle_destroyed_rewards_enabled != Some(true)
        {
            return Ok(());
        }
        let Some(recipient) = progression::RewardRecipient::from_active(actor) else {
            return Ok(());
        };
        // Respawns can reuse the same object and generation. Only one death per
        // object fits in a recorded update, whose sequence survives a refused write.
        let id = format!(
            "vehicle-{}-{}-{:08x}",
            recipient.reservation_id, self.sequence, death.object
        );
        let mut reward = recipient.event(id, progression::RewardKind::EnemyVehicleDestroyed, 1);
        if character.frago_bonus_enabled == Some(true) {
            let assignment = match assignments {
                Some(rows) => rows
                    .get(usize::from(actor.squad_catalog.squad_index()))
                    .and_then(|row| row.as_ref())
                    .map(|row| row.assignment),
                None => self.frago_assignment(actor),
            };
            let p = death.position;
            reward =
                self.frago_with_assignment(reward, actor, Some([p.x, p.y, p.z]), frame, assignment);
        }
        progression::check_rewards(std::slice::from_ref(&reward))?;
        audit.push(json!({"op":"vehicle_destroyed_reward","vehicle":death.object,"reward":reward}));
        self.commit_rewards(vec![reward]);
        Ok(())
    }
}
