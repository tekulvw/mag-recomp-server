//! LOCAL DIAGNOSTIC (headless simulation only): drives prepared roads with
//! nobody in the way and records what the vehicle does and touches
//! (`MAG_SIM_DRIVE_ROUTES`, docs/headless-simulation.md).
//!
//! It moves no vehicle of the world: each drive begins where the catalog puts
//! the vehicle and exists only here. It meets the map and the structures that
//! stand when it runs, without the gates its own road needs gone.
use super::{road::HEIGHTS_M, *};
use crate::{
    bot_structure_collision::objective_of, headless_sim::DriveRoutes, vehicle_driving::angles,
};

const TICK: Duration = Duration::from_millis(50);
/// No road takes this long.
const LONGEST: Duration = Duration::from_secs(600);
/// The wheels stand at this part of the half extents.
const WHEELS: f64 = 0.8;
/// The most crossings one road's record lists.
const MOST_CROSSINGS: usize = 20;
const WORK: usize = 4_000_000;

/// A stretch of the road along which the body's outline meets something.
struct Crossing {
    what: String,
    /// Where it was met first.
    at: [f64; 3],
    height_m: f64,
    from_m: f64,
    to_m: f64,
}

#[derive(Default)]
struct Drives {
    seconds: f64,
    longest_step_m: f64,
    pitch_deg: f64,
    roll_deg: f64,
    gaps: (f64, usize),
    widest_gap_m: f64,
    no_ground: usize,
    crossings: Vec<Crossing>,
    /// How far from the end the front was first in the trigger box.
    touches_from_end_m: Option<f64>,
}

impl<W: Write> Engine<W> {
    /// Drive each named road once and record it as `sim_route_survey`.
    pub(crate) fn survey_routes(
        &mut self,
        which: &DriveRoutes,
        now: Duration,
        wall: u64,
    ) -> Result<(), String> {
        let routes = self.vehicle_routes.clone();
        let routes = routes.ok_or("MAG_SIM_DRIVE_ROUTES: this match has no vehicle routes")?;
        let chosen: Vec<_> = match which {
            DriveRoutes::All => routes.all().cloned().collect(),
            DriveRoutes::Named(names) => names
                .iter()
                .map(|name| {
                    let route = routes.named(name).cloned();
                    route.ok_or_else(|| format!("MAG_SIM_DRIVE_ROUTES: no route {name:?}"))
                })
                .collect::<Result<_, _>>()?,
        };
        for route in chosen {
            let mut record = json!({"op":"sim_route_survey","timestamp_ms":now.as_millis() as u64,
                "route":route.name,"vehicle_index":route.vehicle,
                "alternative":route.alternative,"parked":route.parked,
                "needs":route.needs.iter().map(|need| need.objective).collect::<Vec<_>>()});
            if let Err(error) = self.survey(&route, &mut record) {
                record["arrived"] = json!(false);
                record["error"] = json!(error);
            }
            self.record(record, wall)?;
        }
        Ok(())
    }

    fn survey(&self, route: &Arc<Route>, record: &mut Value) -> Result<(), &'static str> {
        let vehicle = self
            .ground_vehicles
            .as_ref()
            .and_then(|catalog| catalog.vehicle(route.vehicle))
            .ok_or("vehicle_not_found")?;
        let mut pose = Pose {
            position: vehicle.position,
            rotation: vehicle.rotation,
        };
        let track = self.track(route)?;
        let length = track.length();
        record["length_m"] = json!(rounded(length));
        let mut drive = Drive::start(track, body(route), pose)?;
        let body = body(route);
        let half_length = body.half_length;
        let gone = |label: &str| {
            let mut needs = route.needs.iter().filter(|need| need.destroyed);
            needs.any(|need| objective_of(label) == Some(need.objective))
        };
        let counts = |label: &str| !gone(label);
        let level = self.level();
        let allowed = Allowed {
            stop_at: None,
            top_speed: CRUISE_MPS,
        };
        let mut drives = Drives::default();
        let (mut arrived, mut stood) = (false, Duration::ZERO);
        let mut elapsed = Duration::ZERO;
        while elapsed < LONGEST && !arrived {
            elapsed += TICK;
            let before = pose;
            let mut work = WORK;
            let moved = drive.step(allowed, TICK, |point| {
                level.ground(point, counts, &mut work).ok().flatten()
            })?;
            pose = moved.pose;
            arrived = moved.arrived;
            stood = if moved.speed > 0. {
                Duration::ZERO
            } else {
                stood + TICK
            };
            if stood > Duration::from_secs(10) {
                return Err("it_stands");
            }
            let along = drive.along();
            drives.look_at_step(before, pose);
            drives.look_at_wheels(&level, pose, &body, &counts);
            let from_end = length - along - half_length;
            drives.look_at_outline(&level, pose, &body, along, &counts);
            if let Goal::Delivery(token) = route.goal {
                if self.touches_arrival(token, &drive, pose) {
                    drives.touches_from_end_m.get_or_insert(from_end);
                }
                if arrived {
                    let at = [pose.position.x, pose.position.y, pose.position.z];
                    let (has, over) = self
                        .arrival_container(token, pose.position)
                        .unwrap_or_default();
                    record["origin_in_the_box"] =
                        json!(self.arrival_box_meets(token, at.map(f64::from), 0.));
                    record["container_known"] = json!(has);
                    record["container_over_origin"] = json!(over);
                }
            }
        }
        drives.seconds = elapsed.as_secs_f64();
        record["arrived"] = json!(arrived);
        drives.describe(record, length - half_length);
        Ok(())
    }
}

/// A point of the body, given to its left, over the ground and ahead.
fn on_body(pose: Pose, clearance: f64, [left, up, ahead]: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = pose.rotation.map(f64::from);
    let [a, b, c] = [left, up - clearance, ahead];
    let at = pose.position;
    [
        f64::from(at.x)
            + a * (1. - 2. * (y * y + z * z))
            + b * 2. * (x * y - w * z)
            + c * 2. * (x * z + w * y),
        f64::from(at.y)
            + a * 2. * (x * y + w * z)
            + b * (1. - 2. * (x * x + z * z))
            + c * 2. * (y * z - w * x),
        f64::from(at.z)
            + a * 2. * (x * z - w * y)
            + b * 2. * (y * z + w * x)
            + c * (1. - 2. * (x * x + y * y)),
    ]
}

const CORNERS: [[f64; 2]; 4] = [[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]];

impl Drives {
    fn look_at_step(&mut self, before: Pose, pose: Pose) {
        let (a, b) = (before.position, pose.position);
        let step = f64::from((a.x - b.x).hypot(a.z - b.z).hypot(a.y - b.y));
        self.longest_step_m = self.longest_step_m.max(step);
        let (_, pitch, roll) = angles(pose.rotation.map(f64::from));
        self.pitch_deg = self.pitch_deg.max(pitch.abs().to_degrees());
        self.roll_deg = self.roll_deg.max(roll.abs().to_degrees());
    }

    fn look_at_wheels(
        &mut self,
        level: &road::Level,
        pose: Pose,
        body: &Body,
        counts: &impl Fn(&str) -> bool,
    ) {
        for [left, ahead] in CORNERS {
            let wheel = [
                left * WHEELS * body.half_width,
                0.,
                ahead * WHEELS * body.half_length,
            ];
            let wheel = on_body(pose, body.clearance, wheel);
            match level.ground(wheel, counts, &mut { WORK }) {
                Ok(Some(ground)) => {
                    let gap = (wheel[1] - ground).abs();
                    self.gaps = (self.gaps.0 + gap, self.gaps.1 + 1);
                    self.widest_gap_m = self.widest_gap_m.max(gap);
                }
                _ => self.no_ground += 1,
            }
        }
    }

    fn look_at_outline(
        &mut self,
        level: &road::Level,
        pose: Pose,
        body: &Body,
        along: f64,
        counts: &impl Fn(&str) -> bool,
    ) {
        for height in HEIGHTS_M {
            let corners = CORNERS.map(|[left, ahead]| {
                let corner = [left * body.half_width, height, ahead * body.half_length];
                on_body(pose, body.clearance, corner)
            });
            for side in 0..4 {
                let (start, end) = (corners[side], corners[(side + 1) % 4]);
                for (what, at) in level.crossed(start, end, counts) {
                    self.note(what, at, height, along);
                }
            }
        }
    }

    fn note(&mut self, what: String, at: [f64; 3], height_m: f64, along: f64) {
        let same = self.crossings.iter_mut().rev().find(|crossing| {
            crossing.what == what && crossing.height_m == height_m && along - crossing.to_m < 1.
        });
        match same {
            Some(crossing) => crossing.to_m = along,
            None => self.crossings.push(Crossing {
                what,
                at,
                height_m,
                from_m: along,
                to_m: along,
            }),
        }
    }

    fn describe(&self, record: &mut Value, end: f64) {
        record["seconds"] = json!(rounded(self.seconds));
        record["longest_step_m"] = json!(rounded(self.longest_step_m));
        record["steepest_pitch_deg"] = json!(rounded(self.pitch_deg));
        record["steepest_roll_deg"] = json!(rounded(self.roll_deg));
        record["mean_wheel_gap_m"] = json!(rounded(self.gaps.0 / self.gaps.1.max(1) as f64));
        record["largest_wheel_gap_m"] = json!(rounded(self.widest_gap_m));
        record["wheels_without_ground"] = json!(self.no_ground);
        // Metres are counted back from where the vehicle stands at the end.
        let crossings: Vec<_> = self
            .crossings
            .iter()
            .take(MOST_CROSSINGS)
            .map(|crossing| {
                json!({"what":crossing.what,"at":crossing.at,"height_m":crossing.height_m,
                    "from_m":rounded(crossing.from_m),"to_m":rounded(crossing.to_m),
                    "from_end_m":rounded(end - crossing.to_m)})
            })
            .collect();
        record["crossings"] = json!(crossings);
        record["crossings_found"] = json!(self.crossings.len());
        record["front_in_the_box_from_end_m"] = json!(self.touches_from_end_m.map(rounded));
    }
}
