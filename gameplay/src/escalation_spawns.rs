//! Escalation's objective-controlled spawn points in the running engine.
//!
//! The 2.12 client offers a base's bunker spawn while the bunker stands and a
//! helicopter insertion while its spawn objective is Completed (see
//! `escalation_config`, "Forward spawns"). The server keeps the same rule in
//! the world's spawn catalog and every player's squad catalog: an open point
//! is active, a closed one is not. A selection or a life start then follows
//! the ordinary catalog checks (the squad lists the point, the point is active
//! and a life can start there), so only the owning team's squads can use it,
//! and a closed point is refused and replaced at the next life as any
//! withdrawn forward spawn is. Worlds without an Escalation match never reach
//! this.
use crate::*;

impl<W: Write> Engine<W> {
    /// Bring every catalog in line with the match's forward spawns. Players
    /// whose catalog changed get the new spawn availability.
    pub(crate) fn sync_escalation_forward_spawns(
        &mut self,
        now: Duration,
    ) -> Result<(), &'static str> {
        let (Some(game), Some(config)) = (&self.escalation, &self.escalation_config) else {
            return Ok(());
        };
        let wanted: Vec<(u16, u32, bool)> = config
            .forward_spawns()
            .map(|fsp| {
                (
                    fsp.spawn.index,
                    fsp.spawn.token.0,
                    game.game().forward_spawn_open(&fsp),
                )
            })
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let apply = |catalog: &mut spawn_catalog::SpawnCatalog| -> Result<bool, &'static str> {
            let mut changed = false;
            for &(index, token, open) in &wanted {
                if catalog.point_active(index) != open {
                    catalog.set_runtime_point_active(index, token, open)?;
                    changed = true;
                }
            }
            Ok(changed)
        };
        let differs = |catalog: &spawn_catalog::SpawnCatalog| {
            wanted
                .iter()
                .any(|&(index, _, open)| catalog.point_active(index) != open)
        };
        if let Some(catalog) = &mut self.spawn_catalog {
            apply(catalog)?;
        }
        let mut availability = None;
        for actor in self.peers.values_mut().chain(self.active.iter_mut()) {
            if !differs(&actor.squad_catalog) {
                continue;
            }
            apply(std::sync::Arc::make_mut(&mut actor.squad_catalog))?;
            if actor.initial_objects.is_some() {
                if availability.is_none() {
                    availability =
                        Some(replication::SpawnAvailability::encode_update_with_profile(
                            1,
                            now.as_millis() as u32,
                            &actor.squad_catalog,
                            self.wire_profile,
                        )?);
                }
                // State a client on its deploy screen needs, never re-sent.
                if let Some(packet) = &availability {
                    actor.queue_state_shared(packet.clone());
                }
            }
        }
        Ok(())
    }

    /// Destroy a base's bunker in the running match (its forward spawn
    /// closes). Escalation simulates no demolition yet; this is the entry a
    /// destruction will use.
    #[cfg(test)]
    pub(crate) fn destroy_escalation_bunker(
        &mut self,
        token: escalation_config::Token,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let mut game = self.escalation.clone().ok_or("escalation_match_required")?;
        let step = game.destroy_bunker(token, now.as_millis() as u32)?;
        self.commit_escalation_step(game, step, now, wall)
    }
}
