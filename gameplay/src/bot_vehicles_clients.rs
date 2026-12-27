//! What the clients are told of the vehicles a trip moves.
//!
//! The server moves the vehicle, so each client that has it is sent one pose a
//! tick, and none while it stands. One on its deploy screen gets the present
//! pose when it is back.
use super::*;

/// Whether a client has every vehicle and takes updates.
fn has_vehicles(actor: &Active, batches: usize) -> bool {
    actor.initial_objects.is_some()
        && actor.ready_for_updates
        && actor.ground_vehicle_batch >= batches
}

impl<W: Write> Engine<W> {
    /// Queue one update of a vehicle for every client that has it, except the
    /// one of player `but`. The others are told when they are back, or when
    /// they no longer wait for its wheel (`wheel_pause`).
    pub(super) fn show_vehicle(
        &mut self,
        update: OwnerDynamics,
        but: Option<u16>,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packet = update.encode_relay(self.wire_profile, now.as_millis() as u32)?;
        let batches = self.ground_batches();
        let paused = self.bot_vehicles.paused_player(update.index);
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            let player = actor.reservation.player;
            if Some(player) == but {
                continue;
            }
            if has_vehicles(actor, batches) && paused != Some(player) {
                actor.queue_shared(packet.clone());
            } else {
                let missed = self.bot_vehicles.missed.entry(player).or_default();
                missed.insert(update.index);
            }
        }
        Ok(())
    }

    fn ground_batches(&self) -> usize {
        let catalog = self.ground_vehicles.as_ref();
        catalog.map_or(0, |catalog| catalog.batch_count())
    }

    /// Send the players who are back where the vehicles they missed are now.
    pub(super) fn tell_returned(&mut self, now: Duration) -> Result<(), &'static str> {
        if self.bot_vehicles.missed.is_empty() {
            return Ok(());
        }
        let batches = self.ground_batches();
        let mut missed = std::mem::take(&mut self.bot_vehicles.missed);
        let actors = || self.active.iter().chain(self.peers.values());
        missed.retain(|&player, _| actors().any(|actor| actor.reservation.player == player));
        let drivers: BTreeMap<_, _> = missed
            .values()
            .flatten()
            .map(|&index| (index, self.ground_driver_owner(index)))
            .collect();
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            let player = actor.reservation.player;
            if !missed.contains_key(&player) || !has_vehicles(actor, batches) {
                continue;
            }
            // The one it waits for the wheel of comes later.
            let told = missed.get_mut(&player).map(|missed| {
                missed.extract_if(.., |index| {
                    self.bot_vehicles.paused_player(*index) != Some(player)
                })
            });
            for index in told.into_iter().flatten() {
                let runtime = self.ground_runtime.as_ref();
                let Some(vehicle) = runtime.and_then(|runtime| runtime.get(index)) else {
                    continue;
                };
                // Its own client knows better where a vehicle it drives is.
                if drivers.get(&index) == Some(&Some(player)) {
                    continue;
                }
                let present = OwnerDynamics {
                    index,
                    position: Some(vehicle.pose.position),
                    rotation_xyzw: Some(vehicle.pose.rotation),
                    brake: vehicle.driver_controls.brake,
                    throttle: vehicle.driver_controls.throttle,
                    smoke_screen: None,
                };
                let packet = present.encode_relay(self.wire_profile, now.as_millis() as u32)?;
                actor.queue_shared(packet);
            }
        }
        missed.retain(|_, missed| !missed.is_empty());
        self.bot_vehicles.missed = missed;
        Ok(())
    }
}
