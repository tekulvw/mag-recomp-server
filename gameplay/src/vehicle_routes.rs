//! The prepared roads bots drive a map's vehicles along
//! (docs/worker-match-profiles.md, `vehicle_routes`).
//!
//! A road is a line of ground points from where a vehicle is parked to a goal,
//! worked out offline from the 2.12 level collision for one size of body. The
//! file is written by `tools/extraction/project-retail-v212-vehicle-routes.py`
//! and stays private. Loading and binding check it; nothing here drives.
use crate::{ground_vehicles, retail_build};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

pub const FORMAT: &str = "mag_vehicle_routes";
/// The only build these roads are prepared for.
const SOURCE_SET: &str = "retail-v2.12";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const WORLD_SIDE: f64 = 2048.;
/// How far apart two points that follow each other may be, in metres.
const STEP: std::ops::RangeInclusive<f64> = 0.5..=5.;
/// How far from its vehicle's place a road may begin, on the ground plane.
const START_WITHIN_M: f64 = 3.;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum VehicleKind {
    Escort,
    Apc,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Goal {
    /// The Arrival of this objective token.
    Delivery(u32),
    /// The objective or post of this object index.
    Objective(u16),
    /// The bunker line in front of the squad's first objective.
    BunkerLine,
    /// A place beside the Escorts' roads, for an APC whose stand is on one: a
    /// short road, open from the start of a match, that ends clear of them all.
    Aside,
}

/// What must hold for a route to be open.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Need {
    pub objective: u16,
    /// `false`: it must stand, as a bridge under the wheels must.
    pub destroyed: bool,
}

#[derive(Debug)]
pub(crate) struct Route {
    pub name: String,
    pub vehicle: u16,
    #[cfg_attr(not(test), expect(dead_code, reason = "for the APC trips"))]
    pub kind: VehicleKind,
    pub goal: Goal,
    /// 0 for the main road; others in the order to try them.
    pub alternative: u8,
    pub needs: Vec<Need>,
    /// Vehicles this route goes round while they stand at their start.
    pub parked: Vec<u16>,
    /// Half width and half length of the body it was computed for, metres.
    pub half_extents: [f64; 2],
    /// Ground points on the vehicle's origin line, 0.5 to 5 m apart.
    pub points: Arc<[[f64; 3]]>,
}

/// The prepared roads of one map.
#[derive(Debug)]
pub(crate) struct Routes {
    map_name: String,
    /// By vehicle, each vehicle's main roads first.
    routes: Vec<Arc<Route>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    schema_version: u32,
    source_set: String,
    map_name: String,
    source: Source,
    routes: Vec<Row>,
}
/// The files the projector read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    study_sha256: String,
    ground_catalog_sha256: String,
    goals_sha256: String,
    /// `null` for a mode that places no structures.
    placed_structures_sha256: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    name: String,
    vehicle: u16,
    kind: VehicleKind,
    goal: Goal,
    alternative: u8,
    needs: Vec<Need>,
    parked: Vec<u16>,
    half_extents: [f64; 2],
    points: Vec<[f64; 3]>,
}

/// An error and the road it is about.
fn about(error: &str, road: &str) -> String {
    format!("{error}: road {road:?}")
}

/// A line a vehicle can be driven along: inside the world, its points neither
/// on top of each other nor so far apart that the ground between is unknown.
fn drivable(points: &[[f64; 3]]) -> bool {
    points.len() >= 2
        && points.iter().all(|[x, y, z]| {
            y.is_finite() && (0. ..=WORLD_SIDE).contains(x) && (0. ..=WORLD_SIDE).contains(z)
        })
        && points.windows(2).all(|pair| {
            let step: f64 = (0..3).map(|i| (pair[1][i] - pair[0][i]).powi(2)).sum();
            STEP.contains(&step.sqrt())
        })
}

impl Row {
    fn route(self) -> Result<Route, String> {
        let mut needed = BTreeSet::new();
        let mut round = BTreeSet::from([self.vehicle]);
        if self.name.is_empty()
            || !self
                .half_extents
                .iter()
                .all(|half| half.is_finite() && *half > 0.)
            || !self.needs.iter().all(|need| needed.insert(need.objective))
            || !self.parked.iter().all(|&vehicle| round.insert(vehicle))
            || self.goal == Goal::Aside && (self.kind != VehicleKind::Apc || !self.needs.is_empty())
        {
            return Err(about("invalid_vehicle_route", &self.name));
        }
        if !drivable(&self.points) {
            return Err(about("invalid_vehicle_route_points", &self.name));
        }
        Ok(Route {
            name: self.name,
            vehicle: self.vehicle,
            kind: self.kind,
            goal: self.goal,
            alternative: self.alternative,
            needs: self.needs,
            parked: self.parked,
            half_extents: self.half_extents,
            points: self.points.into(),
        })
    }
}

impl Routes {
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("vehicle_routes_too_large"));
        }
        Self::from_json(&text)
    }
    pub(crate) fn from_json(text: &str) -> io::Result<Self> {
        let document: Document = serde_json::from_str(text).map_err(io::Error::other)?;
        Self::new(document).map_err(io::Error::other)
    }
    fn new(document: Document) -> Result<Self, String> {
        let digest =
            |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
        let source = &document.source;
        if document.format != FORMAT
            || document.schema_version != 1
            || document.map_name.is_empty()
            || document.routes.is_empty()
            || !digest(&source.study_sha256)
            || !digest(&source.ground_catalog_sha256)
            || !digest(&source.goals_sha256)
            || !source
                .placed_structures_sha256
                .as_deref()
                .is_none_or(digest)
        {
            return Err("invalid_vehicle_routes".into());
        }
        if document.source_set != SOURCE_SET {
            return Err("vehicle_routes_are_not_from_retail_v212".into());
        }
        let mut routes: Vec<Arc<Route>> = Vec::with_capacity(document.routes.len());
        for row in document.routes {
            let route = row.route()?;
            if routes.iter().any(|other| {
                other.name == route.name
                    || (other.vehicle, other.goal, other.alternative)
                        == (route.vehicle, route.goal, route.alternative)
            }) {
                return Err(about("duplicate_vehicle_route", &route.name));
            }
            routes.push(Arc::new(route));
        }
        routes.sort_by_key(|route| (route.vehicle, route.alternative));
        Ok(Self {
            map_name: document.map_name,
            routes,
        })
    }

    /// The roads must be this map's, for vehicles its 2.12 catalog has, and
    /// begin where those are parked. What they lead to and need is checked by
    /// [`Routes::check_objectives`].
    pub(crate) fn bind(
        &self,
        map: &str,
        vehicles: &ground_vehicles::Catalog,
    ) -> Result<(), String> {
        if self.map_name != map {
            return Err("vehicle_routes_map_mismatch".into());
        }
        if !retail_build::by_engine(vehicles.native_elf_sha256())
            .is_some_and(retail_build::Build::is_v212)
        {
            return Err("vehicle_routes_require_retail_v212_vehicles".into());
        }
        for route in &self.routes {
            let vehicle = vehicles
                .vehicle(route.vehicle)
                .filter(|_| {
                    let mut parked = route.parked.iter();
                    parked.all(|&other| vehicles.vehicle(other).is_some())
                })
                .ok_or_else(|| about("vehicle_routes_unknown_vehicle", &route.name))?;
            let [x, _, z] = route.points[0];
            let place = vehicle.position;
            if (x - f64::from(place.x)).hypot(z - f64::from(place.z)) > START_WITHIN_M {
                return Err(about("vehicle_routes_start_elsewhere", &route.name));
            }
        }
        Ok(())
    }

    /// The match must have every objective a road leads to or needs, by object
    /// index, and every delivery, by the token of its Arrival. A loaded profile
    /// has passed this. Whether an objective can do what a need says (fall, or
    /// stand under the wheels) is for the reader of [`Need`] to find out.
    pub(crate) fn check_objectives(
        &self,
        objective: impl Fn(u16) -> bool,
        delivery: impl Fn(u32) -> bool,
    ) -> Result<(), String> {
        for route in &self.routes {
            let needed = route.needs.iter().all(|need| objective(need.objective));
            let (reached, unknown) = match route.goal {
                Goal::Delivery(token) => (delivery(token), "vehicle_routes_unknown_delivery"),
                Goal::Objective(index) => (objective(index), "vehicle_routes_unknown_objective"),
                Goal::BunkerLine | Goal::Aside => (true, ""),
            };
            if !reached {
                return Err(about(unknown, &route.name));
            }
            if !needed {
                return Err(about("vehicle_routes_unknown_objective", &route.name));
            }
        }
        Ok(())
    }

    /// The routes of `vehicle` to `goal`, main road first.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "for the crews, which pick a road")
    )]
    pub(crate) fn to(&self, vehicle: u16, goal: Goal) -> impl Iterator<Item = &Arc<Route>> + '_ {
        self.of(vehicle).filter(move |route| route.goal == goal)
    }
    pub(crate) fn all(&self) -> impl Iterator<Item = &Arc<Route>> + '_ {
        self.routes.iter()
    }
    /// Every route of `vehicle`, main roads first.
    pub(crate) fn of(&self, vehicle: u16) -> impl Iterator<Item = &Arc<Route>> + '_ {
        let of = move |route: &&Arc<Route>| route.vehicle == vehicle;
        self.routes.iter().filter(of)
    }
    pub(crate) fn named(&self, name: &str) -> Option<&Arc<Route>> {
        self.routes.iter().find(|route| route.name == name)
    }
}

#[cfg(test)]
#[path = "vehicle_routes_tests.rs"]
pub(crate) mod tests;
