//! Drive mode of `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`: a bot drives one
//! vehicle down a prepared road, with `MAG_GAMEPLAY_V212_BOT_CREWS` naming
//! `escorts`.
//!
//! `{"id":..,"drive":{"vehicle":V,"route":"NAME","bot":N}}` puts bot N at the
//! wheel of ground vehicle V, wherever the bot stands, and sends them down the
//! road NAME. Without `route` it takes the vehicle's main road. Without `bot`
//! it takes the bot at the wheel, or else the nearest one of the vehicle's team
//! that is on foot and free. `"open_road":true` first destroys the gates the
//! road needs gone, as `MAG_SIM_COMPLETE_STRUCTURALS` does; the vehicle waits
//! at each until it is down. `{"id":..,"drive":{"vehicle":V,"stop":true}}`
//! ends the drive and lets the bots aboard out.
//!
//! From then on it is an ordinary trip (`bot_vehicles`): it stops for gates,
//! teammates and players who get in, and a player can take the wheel.
use super::*;
use crate::{
    bot_ground_seats::{GroundBoarding, GroundLeaving},
    bot_vehicles::Why,
    ground_seats::PassengerSeat,
    replication::ObjectiveState,
    vehicle_routes::{Goal, Route},
};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DriveRequest {
    /// The ground vehicle's index.
    pub vehicle: u16,
    /// The name of a prepared road of that vehicle; its main one when absent.
    #[serde(default)]
    pub route: Option<String>,
    /// The bot's object index.
    #[serde(default)]
    pub bot: Option<u16>,
    /// Destroy the gates on the road.
    #[serde(default)]
    pub open_road: bool,
    /// End the drive instead.
    #[serde(default)]
    pub stop: bool,
}

/// A drive request ready to commit once its record is written.
pub(crate) enum DrivePlan {
    Start {
        vehicle: u16,
        driver: u16,
        route: Arc<Route>,
        /// None for the bot that is at the wheel.
        boarding: Option<Box<GroundBoarding>>,
        /// The objectives with the gates of the road told to fall.
        opened: Option<Box<acquisition_gameplay_engine::Runtime>>,
    },
    Stop {
        vehicle: u16,
        out: Vec<GroundLeaving>,
    },
}

impl DriveRequest {
    pub(super) fn check(&self, request: &Request, targeted: bool) -> Result<(), &'static str> {
        if targeted
            || request.vehicle.is_some()
            || request.bot.is_some()
            || request.in_front_of_player.is_some()
            || request.position.is_some()
            || request.yaw_deg.is_some()
            || request.snap_to_ground
        {
            return Err("drive_takes_nothing_else");
        }
        if self.stop && (self.route.is_some() || self.bot.is_some() || self.open_road) {
            return Err("stop_takes_nothing_else");
        }
        Ok(())
    }
}

/// A refusal of the wheel, as this request names it.
fn wheel_refusal(code: &'static str) -> &'static str {
    match code {
        "bot_seat_bot_busy" => "bot_busy",
        "bot_seat_in_another_vehicle" => "bot_mounted",
        "bot_seat_side_mismatch" => "bot_vehicle_side_mismatch",
        "bot_seat_occupied" => "vehicle_has_a_driver",
        "bot_seat_vehicle_full" => "vehicle_full",
        "bot_seat_vehicle_not_sent" => "vehicle_not_sent_to_clients",
        "bot_seat_unknown_vehicle" => "vehicle_not_found",
        "bot_seat_vehicle_not_operational" => "vehicle_not_operational",
        other => other,
    }
}

impl<W: Write> Engine<W> {
    pub(super) fn plan_dev_drive(
        &self,
        request: &DriveRequest,
        now: Duration,
        record: &mut Value,
    ) -> Result<Plan, &'static str> {
        let index = request.vehicle;
        if !self.v212_bot_crews().vehicles() {
            return Err("bot_crews_off");
        }
        let vehicle = self
            .current_ground_vehicle(index)
            .ok_or("vehicle_not_found")?;
        if request.stop {
            record["action"] = json!("stop");
            if !self.bot_vehicles.drives(index) && self.bots_aboard(index).next().is_none() {
                return Err("vehicle_not_driven");
            }
            let out = self.plan_bots_out(&vehicle, Vec::new(), now)?;
            return Ok(Plan::Drive(DrivePlan::Stop {
                vehicle: index,
                out,
            }));
        }
        record["action"] = json!("drive");
        let routes = self.vehicle_routes.as_ref().ok_or("no_vehicle_routes")?;
        let route = match &request.route {
            Some(name) => routes.named(name).ok_or("route_not_found")?,
            None => routes
                .of(index)
                .find(|route| route.goal != Goal::Aside)
                .or_else(|| routes.of(index).next())
                .ok_or("vehicle_without_route")?,
        };
        record["route"] = json!(route.name);
        if self.bot_vehicles.drives(index) {
            return Err("vehicle_already_driven");
        }
        self.plan_road(index, route)?;
        let at_wheel = self.bot_driver(index).map(|crew| crew.bot);
        let (driver, boarding) = match request.bot.or(at_wheel) {
            Some(bot) if at_wheel == Some(bot) => (bot, None),
            Some(bot) => {
                if let Some(found) = self.bot_registry.bots.get(&bot) {
                    let busy = bot::busy_with(found)
                        .or(found.dev_held.then_some("dev_hold"))
                        .or(found.crew_walk.then_some("crew_walk"));
                    record["busy_with"] = json!(busy);
                }
                let boarding = self.plan_wheel(bot, index, now).map_err(wheel_refusal)?;
                (bot, Some(Box::new(boarding)))
            }
            None => {
                let (bot, boarding) = self.nearest_driver(&vehicle, now)?;
                (bot, Some(Box::new(boarding)))
            }
        };
        record["object_index"] = json!(driver);
        let mut opened = None;
        if request.open_road {
            let gates: Vec<_> = self
                .closed_needs(route)
                .into_iter()
                .filter(|need| need.destroyed)
                .map(|need| need.objective)
                .collect();
            record["opens"] = json!(gates);
            if !gates.is_empty() {
                let mut runtime = self
                    .acquisition_gameplay
                    .clone()
                    .ok_or("acquisition_structural_unavailable")?;
                for gate in gates {
                    runtime.queue_structural_state(gate, ObjectiveState::Completed)?;
                }
                opened = Some(Box::new(runtime));
            }
        }
        Ok(Plan::Drive(DrivePlan::Start {
            vehicle: index,
            driver,
            route: route.clone(),
            boarding,
            opened,
        }))
    }

    fn plan_wheel(
        &self,
        bot: u16,
        vehicle: u16,
        now: Duration,
    ) -> Result<GroundBoarding, &'static str> {
        let wheel = self
            .ground_driver_seat(vehicle)
            .ok_or("vehicle_without_wheel")?;
        let seat = PassengerSeat {
            vehicle_index: vehicle,
            seat: wheel.seat,
        };
        self.plan_ground_boarding(bot, seat, None, now)
    }

    /// The nearest bot that could take the wheel now.
    fn nearest_driver(
        &self,
        vehicle: &ground_vehicles::Creation,
        now: Duration,
    ) -> Result<(u16, GroundBoarding), &'static str> {
        let place = vehicle.position;
        let mut bots: Vec<_> = self
            .bot_registry
            .bots
            .iter()
            .filter(|(_, bot)| bot.target.squad.team() == vehicle.team)
            .filter_map(|(&index, bot)| {
                let at = bot.target.runtime?.position;
                let far = (at.x - place.x).hypot(at.y - place.y).hypot(at.z - place.z);
                Some((far, index))
            })
            .collect();
        bots.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut refusal = "no_free_bot";
        for (_, bot) in bots {
            match self
                .plan_wheel(bot, vehicle.index, now)
                .map_err(wheel_refusal)
            {
                Ok(boarding) => return Ok((bot, boarding)),
                // Another bot may be free; nobody can use this vehicle.
                Err("bot_not_alive" | "bot_busy" | "bot_mounted" | "bot_vehicle_side_mismatch") => {
                }
                Err(code) => {
                    refusal = code;
                    break;
                }
            }
        }
        Err(refusal)
    }

    pub(super) fn commit_dev_drive(
        &mut self,
        plan: DrivePlan,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match plan {
            DrivePlan::Start {
                vehicle,
                driver,
                route,
                boarding,
                opened,
            } => {
                if let Some(boarding) = boarding {
                    self.take_ground_seat(*boarding, "dev_placement", now, wall)?;
                }
                if let Some(runtime) = opened {
                    self.acquisition_gameplay = Some(*runtime);
                }
                self.bot_vehicles
                    .queue(vehicle, driver, route, Why::Requested);
            }
            DrivePlan::Stop { vehicle, out } => {
                self.stop_vehicle(vehicle, now, wall)?;
                for leaving in out {
                    self.leave_ground_seat(leaving, "dev_placement", now, wall)?;
                }
            }
        }
        Ok(())
    }
}
