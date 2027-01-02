//! Retire damage attribution without changing the replicated hit.
use crate::Engine;
use std::io::Write;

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
}
