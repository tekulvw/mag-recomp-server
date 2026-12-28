//! Moves one vehicle along one prepared line: its speed, its bends and slopes,
//! where its wheels stand and where it must stop. Nothing here knows the
//! world; the caller says what is allowed and how high the ground is.
//!
//! All distances along a line, and all speeds, are measured on the ground
//! plane. A vehicle's nose is its own +z, its left side is its own +x and a
//! facing turns +z towards +x, as in placement requests and in the reports of
//! a client that drives.
use crate::{acquisition_ground_runtime::Pose, replication::CharacterPosition};
use std::{sync::Arc, time::Duration};

pub(crate) const CRUISE_MPS: f64 = 9.0;
pub(crate) const WALKING_MPS: f64 = 1.5;
pub(crate) const CREEP_MPS: f64 = 1.0;

/// How it gains and loses speed, m/s².
const SPEEDS_UP: f64 = 2.5;
const BRAKES: f64 = 4.0;
/// The most sideways acceleration on a bend, m/s².
const SIDEWAYS: f64 = 3.0;
/// The most it turns for each metre driven, radians: a circle of 5 m radius.
/// Below 1 m/s it turns as fast as at 1 m/s.
const TURNS_PER_METRE: f64 = 0.2;
/// How finely the noses it can have on the way are looked at, radians.
const NOSES: f64 = 0.15;
/// The slowest it takes a corner that is tighter than that.
const CORNER_MPS: f64 = 0.4;
/// Up to this slope it keeps its speed; at the second it does 5 m/s.
const GENTLE_SLOPE: f64 = 10.0;
const STEEP_SLOPE: f64 = 25.0;
const STEEP_MPS: f64 = 5.0;
/// A nose this far off the road (radians) slows it, down to `ASKEW_MPS`.
const ASKEW: [f64; 2] = [0.1, 0.8];
const ASKEW_MPS: f64 = 0.5;
/// The most pitch and roll change in a second, radians.
const LEANS: f64 = 40.0 * std::f64::consts::PI / 180.0;
/// The most its height changes in a second. The steepest road needs 2.4 m/s;
/// only a ledge meets this.
const LIFTS: f64 = 4.0;
/// A start beside the line, or higher than its ground, is made up for by one
/// metre in the first of these driven. If something is in that way, the others
/// may do. From farther off than `FAR_OFF` it comes over by the last at once, or
/// it would need hundreds of metres of clear ground.
const RUN_INS: [f64; 3] = [5.0, 3.0, 2.0];
pub(crate) const FAR_OFF: f64 = 12.0;
/// Where the wheels stand and which part of the line gives the facing, as
/// parts of the half extents.
const WHEELS: f64 = 0.8;
const FACING: f64 = 0.6;
/// The farthest from the line it begins, metres.
pub(crate) const REACH: f64 = 30.0;
/// The most its nose may be off the line there, degrees, unless it stands this
/// near the first point.
const FACES_ALONG: f64 = 100.0;
const AT_START: f64 = 3.0;
/// Ground farther than this from the height asked about is another level: the
/// bed under a bridge, or a roof.
const LEVEL: f64 = 3.0;
/// It doesn't set off for less room than this, metres.
const WORTH_MOVING: f64 = 0.1;
/// How far short of a stop it aims to stand, metres. On a bend its front can be
/// this much nearer to the stop than it is counted.
const STOPS_SHORT: f64 = 0.25;
/// Coming farther along than this in one `GRID` of its way, metres, it cuts
/// across a bend.
const CUTS_ACROSS: f64 = 1.2 * GRID;
/// Less room than this is rounding, metres.
const NO_ROOM: f64 = 1e-6;
/// How far beside the line's end still counts as there, metres.
const AT_END: f64 = 0.5;
/// Longer ticks are cut to this, and driven in pieces of at most the second.
const LONGEST_TICK: Duration = Duration::from_millis(100);
const PIECE_S: f64 = 0.05;
/// The distance between two speed limits kept for a line, metres.
const GRID: f64 = 0.25;
/// Points nearer than this on the ground plane are one point.
const SAME_POINT: f64 = 1e-3;

/// The prepared line with its length.
#[derive(Debug)]
pub(crate) struct Track {
    points: Vec<[f64; 3]>,
    /// Metres along of each point; rises strictly.
    along: Vec<f64>,
}

impl Track {
    pub(crate) fn new(points: Arc<[[f64; 3]]>) -> Result<Self, &'static str> {
        if points.iter().flatten().any(|value| !value.is_finite()) {
            return Err("vehicle_track_not_finite");
        }
        let mut track = Self {
            points: Vec::with_capacity(points.len()),
            along: Vec::with_capacity(points.len()),
        };
        for point in points.iter() {
            let far = match track.points.last() {
                Some(last) => (point[0] - last[0]).hypot(point[2] - last[2]),
                None => 0.,
            };
            if track.points.is_empty() || far >= SAME_POINT {
                track.along.push(track.length() + far);
                track.points.push(*point);
            }
        }
        if track.points.len() < 2 {
            return Err("vehicle_track_too_short");
        }
        Ok(track)
    }

    /// Metres on the ground plane, as every distance along.
    pub(crate) fn length(&self) -> f64 {
        self.along.last().copied().unwrap_or(0.)
    }

    /// The ground point `s` metres along.
    pub(crate) fn at(&self, s: f64) -> [f64; 3] {
        let s = s.clamp(0., self.length());
        let next = self
            .along
            .partition_point(|along| *along <= s)
            .clamp(1, self.points.len() - 1);
        let (from, to) = (self.points[next - 1], self.points[next]);
        let part = (s - self.along[next - 1]) / (self.along[next] - self.along[next - 1]);
        std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * part)
    }

    /// Metres along of the nearest point, and how far off it is on the ground
    /// plane. Where the line crosses over itself, the part on the level of
    /// `from` counts.
    pub(crate) fn nearest(&self, from: [f64; 3]) -> (f64, f64) {
        self.nearest_between(from, [0., self.length()], LEVEL)
    }

    /// The same among the pieces of the line that reach into this part of it,
    /// with what is farther up or down than `level` on another one.
    fn nearest_between(&self, from: [f64; 3], [start, end]: [f64; 2], level: f64) -> (f64, f64) {
        let last = self.points.len() - 1;
        let first = self.along[1..last].partition_point(|along| *along < start);
        let count = self.along[..last].partition_point(|along| *along <= end);
        let pieces = first..count.max(first + 1);
        let mut best = (true, f64::INFINITY, 0.);
        for piece in pieces {
            let (ends, along) = (&self.points[piece..=piece + 1], self.along[piece]);
            let (a, b) = (ends[0], ends[1]);
            let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
            let part = (((from[0] - a[0]) * dx + (from[2] - a[2]) * dz) / (dx * dx + dz * dz))
                .clamp(0., 1.);
            let off = (a[0] + dx * part - from[0]).hypot(a[2] + dz * part - from[2]);
            let other_level = (a[1] + (b[1] - a[1]) * part - from[1]).abs() > level;
            if (other_level, off) < (best.0, best.1) {
                best = (other_level, off, along + dx.hypot(dz) * part);
            }
        }
        (best.2, best.1)
    }

    /// The facing from a point `reach` metres back to one as far ahead.
    fn facing(&self, s: f64, reach: f64) -> f64 {
        facing_between(|s| self.at(s), s, reach)
    }

    /// The square of the speed each `GRID` metres of the line allow a body
    /// that takes its facing from `reach` metres either way. A limit holds
    /// from `reach` before to `reach` after what asks for it, and falls no
    /// faster along the line than the brakes can follow.
    fn limits(&self, reach: f64) -> Arc<[f64]> {
        let count = (self.length() / GRID).ceil() as usize + 1;
        let facings: Vec<_> = (0..=count)
            .map(|i| self.facing(i as f64 * GRID, reach))
            .collect();
        let own: Vec<_> = (0..count)
            .map(|i| {
                let turns = wrap(facings[i + 1] - facings[i]).abs() / GRID;
                let s = i as f64 * GRID;
                let (back, ahead) = (self.at(s - reach), self.at(s + reach));
                let run = (ahead[0] - back[0]).hypot(ahead[2] - back[2]).max(GRID);
                let slope = ((ahead[1] - back[1]) / run).atan().abs().to_degrees();
                on_bend(turns).min(on_slope(slope))
            })
            .collect();
        let around = (reach / GRID).ceil() as usize;
        let mut limits: Vec<_> = (0..count)
            .map(|i| {
                own[i.saturating_sub(around)..(i + around + 1).min(count)]
                    .iter()
                    .fold(CRUISE_MPS, |least, limit| least.min(*limit))
                    .powi(2)
            })
            .collect();
        for i in (1..count).rev() {
            limits[i - 1] = limits[i - 1].min(limits[i] + 2. * BRAKES * GRID);
        }
        limits.into()
    }
}

/// The speed for a bend that turns this many radians a metre.
fn on_bend(turns: f64) -> f64 {
    let speed = (SIDEWAYS / turns.max(1e-9)).sqrt().min(CRUISE_MPS);
    // A little over what it can turn, the nose is a degree late and catches
    // up. Beyond that only creeping keeps it on the road.
    if turns > 1.1 * TURNS_PER_METRE {
        speed.min((TURNS_PER_METRE / turns).max(CORNER_MPS))
    } else {
        speed
    }
}

fn on_slope(degrees: f64) -> f64 {
    let steep = ((degrees - GENTLE_SLOPE) / (STEEP_SLOPE - GENTLE_SLOPE)).clamp(0., 1.);
    CRUISE_MPS - (CRUISE_MPS - STEEP_MPS) * steep
}

/// The speed for a nose this many radians off the road.
fn askew(off: f64) -> f64 {
    let part = ((off.abs() - ASKEW[0]) / (ASKEW[1] - ASKEW[0])).clamp(0., 1.);
    CRUISE_MPS - (CRUISE_MPS - ASKEW_MPS) * part
}

/// The least a nose this far off comes round for each metre driven.
fn comes_round(off: f64) -> f64 {
    turns_at(askew(off))
}

/// The most it turns for each metre driven at this speed: when it is fast the
/// sideways limit slows it.
fn turns_at(speed: f64) -> f64 {
    (TURNS_PER_METRE * (1. / speed).max(1.)).min(SIDEWAYS / speed.powi(2))
}

/// An angle as the same one within half a turn of zero.
fn wrap(angle: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (angle + PI).rem_euclid(TAU) - PI
}

/// `value` moved towards zero by `by`, and no farther.
fn faded(value: f64, by: f64) -> f64 {
    value.signum() * (value.abs() - by).max(0.)
}

/// Whether a nose with this facing is turned too far from the line to begin `s`
/// along it, from `ground`.
fn faces_away(track: &Track, reach: f64, facing: f64, s: f64, ground: [f64; 3]) -> bool {
    let first = track.at(0.);
    wrap(track.facing(s, reach) - facing).abs() > FACES_ALONG.to_radians()
        && (ground[0] - first[0]).hypot(ground[2] - first[2]) > AT_START
}

fn facing_between(at: impl Fn(f64) -> [f64; 3], s: f64, reach: f64) -> f64 {
    let (back, ahead) = (at(s - reach), at(s + reach));
    let (x, z) = (ahead[0] - back[0], ahead[2] - back[2]);
    if x.hypot(z) >= SAME_POINT {
        return x.atan2(z);
    }
    // The line doubles back just here: face where it goes on.
    let here = at(s);
    (ahead[0] - here[0]).atan2(ahead[2] - here[2])
}

/// `value` after a move to `goal` of at most `by`.
fn towards(value: f64, goal: f64, by: f64) -> f64 {
    if (goal - value).abs() <= by {
        goal
    } else {
        value + by * (goal - value).signum()
    }
}

/// The body's corners in the order of every list of four here: how far to the
/// left and to the front.
const CORNERS: [(f64, f64); 4] = [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)];

/// So far to the left and to the front of a facing, as x and z.
fn level_offset(facing: f64, left: f64, front: f64) -> [f64; 2] {
    let (sin, cos) = facing.sin_cos();
    [left * cos + front * sin, front * cos - left * sin]
}

/// Facing, nose up and left side up, in radians, of a unit rotation.
pub(crate) fn angles([x, y, z, w]: [f64; 4]) -> (f64, f64, f64) {
    let nose = [
        2. * (x * z + w * y),
        2. * (y * z - w * x),
        1. - 2. * (x * x + y * y),
    ];
    let (left_up, top_up) = (2. * (x * y + w * z), 1. - 2. * (x * x + z * z));
    (
        nose[0].atan2(nose[2]),
        nose[1].clamp(-1., 1.).asin(),
        left_up.atan2(top_up),
    )
}

/// The rotation (x, y, z, w) of those angles. Of the two that mean the same,
/// the one near `before`: a client may blend from one to the next as they are.
fn rotation(facing: f64, pitch: f64, roll: f64, before: [f32; 4]) -> [f32; 4] {
    let (sf, cf) = (facing / 2.).sin_cos();
    let (sp, cp) = (pitch / 2.).sin_cos();
    let (sr, cr) = (roll / 2.).sin_cos();
    let turned = [
        sf * cp * sr - cf * sp * cr,
        sf * cp * cr + cf * sp * sr,
        cf * cp * sr + sf * sp * cr,
        cf * cp * cr - sf * sp * sr,
    ];
    let same_way: f64 = turned
        .iter()
        .zip(before)
        .map(|(now, before)| now * f64::from(before))
        .sum();
    let sign = if same_way < 0. { -1. } else { 1. };
    turned.map(|part| (part * sign) as f32)
}

/// Speed after `seconds` and metres covered, from `speed`: as fast as `top`,
/// the `room` left and `fits(metres, speed)` allow, within what it can gain and
/// lose. The last `room` can always still be braked in when it could before.
fn advance(
    speed: f64,
    top: f64,
    room: f64,
    seconds: f64,
    fits: impl Fn(f64, f64) -> bool,
) -> (f64, f64) {
    let slowest = (speed - BRAKES * seconds).max(0.);
    let fastest = (speed + SPEEDS_UP * seconds).min(top).max(slowest);
    let metres = |next: f64| (speed + next) / 2. * seconds;
    if room <= NO_ROOM && speed * speed / (2. * BRAKES) <= NO_ROOM {
        return (0., 0.);
    }
    let fits = |next: f64| {
        let far = metres(next);
        far + next * next / (2. * BRAKES) <= room && fits(far, next)
    };
    if fits(fastest) {
        return (fastest, metres(fastest));
    }
    if !fits(slowest) {
        if slowest > 0. {
            return (slowest, metres(slowest));
        }
        // It stands before the time is up: at the stop, or as soon as it can.
        let far = room.max(speed * speed / (2. * BRAKES)).min(metres(0.));
        return (0., far);
    }
    let (mut good, mut bad) = (slowest, fastest);
    for _ in 0..40 {
        let middle = (good + bad) / 2.;
        if fits(middle) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    (good, metres(good))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Body {
    pub half_width: f64,
    pub half_length: f64,
    /// Origin above the ground.
    pub clearance: f64,
}

/// What the surroundings allow in this step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Allowed {
    /// The front of the body must not pass this far along. It never does if
    /// this is at least `along() + half_length + stopping_distance()` when it
    /// first appears; it means to stand 0.25 m short.
    ///
    /// A stop at the line's end, or past it, changes nothing: the front stops
    /// there anyway. With one up to 0.1 m before the end it arrives too. If it is
    /// still a little beside the line there, in a bend, its front can pass that
    /// stop, but not the end.
    pub stop_at: Option<f64>,
    pub top_speed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved {
    pub pose: Pose,
    /// Metres a second, forwards or backwards; never negative.
    pub speed: f64,
    /// As a client that drives reports it: -1 forwards, 1 backwards, 0 for
    /// neither.
    pub throttle: f32,
    /// It is losing speed. Not set while it stands.
    pub brake: bool,
    /// It stands at the end of the line, and says so as long as it does. This
    /// says nothing about the nose: one turned far off the road when it began
    /// close to the end can still be, with the front up to half the body's
    /// length from the end.
    pub arrived: bool,
}

/// What changes as it drives.
#[derive(Clone, Copy, Debug)]
struct State {
    /// How far it is on its way: metres along the line, which `Drive::path`
    /// turns into a place. That is worked out from this alone, so nothing adds
    /// up over a long drive.
    s: f64,
    speed: f64,
    /// Metres still to go back, and whether it has begun to.
    back: Option<f64>,
    backwards: bool,
    facing: f64,
    pitch: f64,
    roll: f64,
    height: f64,
    /// How much higher it stood at the start than its ground there; known
    /// after the first look at the ground.
    lift: Option<f64>,
    /// Pitch, roll and height are what the ground asks for.
    settled: bool,
    pose: Pose,
}

/// How far along the line the vehicle's front is while it comes over to it, less
/// half its length.
///
/// It keeps the direction it stood off the line in. Beside a straight road that
/// is square to it; round a bend it comes to point along the road, and the
/// vehicle is ahead of (or behind) the point of the line its way is taken from.
/// Where exactly its nose points on the way isn't known beforehand, so there are
/// two answers. Stops are kept by the higher one and the caller is told the lower
/// one, so a gate that holds the vehicle never reads as passed.
#[derive(Debug, Default)]
struct Joining {
    /// How far on its way the first entry is; the next are `GRID` apart. From
    /// the last it is on the line, as far along as on its way.
    first: f64,
    /// The least and the most it can be along there. They never fall.
    least: Vec<f64>,
    most: Vec<f64>,
}

impl Joining {
    /// The entry before `s` and the next, and the part of the way between them.
    fn around(&self, entries: &[f64], s: f64) -> Option<(f64, f64, f64)> {
        let cell = ((s - self.first) / GRID).max(0.);
        let entry = cell as usize;
        Some((*entries.get(entry)?, *entries.get(entry + 1)?, cell.fract()))
    }

    fn at_least(&self, s: f64) -> f64 {
        match self.around(&self.least, s) {
            // It cuts across a bend somewhere between the two.
            Some((from, to, _)) if to - from > CUTS_ACROSS => from,
            Some((from, to, part)) => from + (to - from) * part,
            None => s,
        }
    }

    fn at_most(&self, s: f64) -> f64 {
        match self.around(&self.most, s) {
            Some((from, to, _)) if to - from > CUTS_ACROSS => to,
            Some((from, to, part)) => from + (to - from) * part,
            None => s,
        }
    }

    /// How far on its way it is surely not farther along than this.
    fn way_before(&self, along: f64) -> f64 {
        match self.most.partition_point(|entry| *entry <= along) {
            all if all == self.most.len() => along,
            0 => f64::NEG_INFINITY,
            count => self.first + (count - 1) as f64 * GRID,
        }
    }

    /// How far on its way it says it is this far along.
    fn way_to(&self, along: f64) -> f64 {
        match self.least.partition_point(|entry| *entry < along) {
            all if all == self.least.len() => along,
            0 => self.first,
            next => {
                let (from, to) = (self.least[next - 1], self.least[next]);
                let part = match to - from {
                    far if far > CUTS_ACROSS => 1.,
                    far => (along - from) / far,
                };
                self.first + ((next - 1) as f64 + part) * GRID
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Drive {
    track: Arc<Track>,
    limits: Arc<[f64]>,
    body: Body,
    /// Where on the line it began, and what it stood off the line there.
    from: f64,
    off: [f64; 3],
    /// It comes over by a metre in this many.
    run_in: f64,
    joining: Arc<Joining>,
    now: State,
}

impl Drive {
    /// Begin where the vehicle stands. Errors: "vehicle_too_far_from_route"
    /// (over 30 m, or on another level), "vehicle_faces_away_from_route" (over
    /// 100 degrees, unless within 3 m of the start),
    /// "vehicle_joins_route_too_late" (it comes over by 1 m in 5, or in 2 from
    /// over 12 m, and would still be over 0.5 m beside the line at its end; see
    /// `start_by`),
    /// "invalid_vehicle_body", "invalid_vehicle_pose".
    ///
    /// Keep the `Drive` until the trip ends. A new one from where the vehicle is
    /// on its way over to the line can be refused, for its nose or for the road
    /// left.
    pub(crate) fn start(track: Arc<Track>, body: Body, pose: Pose) -> Result<Self, &'static str> {
        Self::start_by(track, body, pose, None)
    }

    /// The ways there are to come over to a line from so far off, as metres driven
    /// for each one across. `start` takes the first.
    pub(crate) fn run_ins(off: f64) -> &'static [f64] {
        if off > FAR_OFF {
            &RUN_INS[RUN_INS.len() - 1..]
        } else {
            &RUN_INS
        }
    }

    /// How many metres it drives for each one across.
    pub(crate) fn run_in(&self) -> f64 {
        self.run_in
    }

    /// The same as `start`, but coming over by one metre in `run_in`.
    pub(crate) fn start_by(
        track: Arc<Track>,
        body: Body,
        pose: Pose,
        run_in: Option<f64>,
    ) -> Result<Self, &'static str> {
        if ![body.half_width, body.half_length]
            .iter()
            .all(|half| half.is_finite() && *half > 0.)
            || !body.clearance.is_finite()
        {
            return Err("invalid_vehicle_body");
        }
        let place = [pose.position.x, pose.position.y, pose.position.z].map(f64::from);
        let rotation = pose.rotation.map(f64::from);
        let norm = rotation.iter().map(|part| part * part).sum::<f64>();
        if !place.iter().all(|value| value.is_finite())
            || !norm.is_finite()
            || (norm - 1.).abs() > 0.01
        {
            return Err("invalid_vehicle_pose");
        }
        let (facing, pitch, roll) = angles(rotation.map(|part| part / norm.sqrt()));
        let ground = [place[0], place[1] - body.clearance, place[2]];
        let (s, far) = track.nearest(ground);
        let on_line = track.at(s);
        let off: [f64; 3] = std::array::from_fn(|axis| ground[axis] - on_line[axis]);
        if far > REACH || off[1].abs() > LEVEL {
            return Err("vehicle_too_far_from_route");
        }
        let reach = FACING * body.half_length;
        if faces_away(&track, reach, facing, s, ground) {
            return Err("vehicle_faces_away_from_route");
        }
        let run_in = run_in.unwrap_or(Self::run_ins(far)[0]);
        let room = (track.length() - body.half_length - s).max(0.);
        if off[0].hypot(off[2]) - room / run_in > AT_END {
            return Err("vehicle_joins_route_too_late");
        }
        let mut drive = Self {
            limits: track.limits(reach),
            track,
            body,
            from: s,
            off,
            run_in,
            joining: Arc::default(),
            now: State {
                s,
                speed: 0.,
                back: None,
                backwards: false,
                facing,
                pitch,
                roll,
                height: place[1],
                lift: None,
                settled: true,
                pose,
            },
        };
        drive.joining = Arc::new(drive.joining());
        Ok(drive)
    }

    /// Works out how far along the line its front can be until it is on the line
    /// with its nose the right way.
    fn joining(&self) -> Joining {
        let half = self.body.half_length;
        let off = self.off[0].hypot(self.off[2]);
        let joined = self.from + off * self.run_in;
        let late = wrap(self.now.facing - self.facing(self.from));
        if off == 0. && late == 0. {
            return Joining::default();
        }
        // The point its way leads the front to counts for the most, and every
        // place the front has with a nose off by one of `lates`. Beside a steep
        // road the front's height may be another level's, so both count.
        let along = |s: f64, lates: [f64; 2]| {
            let around = 1. + half + 4. * (off - (s - self.from).abs() / self.run_in).max(0.);
            let about = [s + half - around, s + half + around];
            let nearest = |front: [f64; 3]| {
                [LEVEL, f64::INFINITY]
                    .map(|level| self.track.nearest_between(front, about, level).0 - half)
            };
            let [a, b] = nearest(self.path(s + half));
            let (mut least, mut most) = (f64::INFINITY, a.max(b));
            let (place, facing) = (self.path(s), self.facing(s));
            let noses = ((lates[1] - lates[0]) / NOSES).ceil().max(1.);
            for nose in 0..=noses as usize {
                let late = lates[0] + (lates[1] - lates[0]) * nose as f64 / noses;
                let [x, z] = level_offset(facing + late, 0., half);
                let [a, b] = nearest([place[0] + x, place[1], place[2] + z]);
                least = least.min(a.min(b));
                most = most.max(a.max(b));
            }
            (least, most)
        };
        // How late the nose can be `GRID` on: a fast vehicle turns the least for
        // each metre, and one that creeps turns at once.
        let later = |lates: [f64; 2], s: f64, on: f64| {
            let bends = wrap(self.facing(on) - self.facing(s));
            let [low, high] = lates.map(|late| {
                let late = late - bends;
                faded(late, comes_round(late) * GRID)
            });
            [low.min(0.), high.max(0.)]
        };
        let before = (self.from / GRID).ceil() as usize;
        let first = self.from - before as f64 * GRID;
        let at = |entry: usize| first + entry as f64 * GRID;
        let (mut least, mut most) = (vec![0.; before], vec![0.; before]);
        let mut lates = [late.min(0.), late.max(0.)];
        for entry in (0..before).rev() {
            lates = later(lates, at(entry + 1), at(entry));
            (least[entry], most[entry]) = along(at(entry), lates);
        }
        lates = [late.min(0.), late.max(0.)];
        let mut highest = f64::NEG_INFINITY;
        for entry in before.. {
            let s = at(entry);
            if entry > before {
                lates = later(lates, at(entry - 1), s);
            }
            let straight = s >= joined && lates[1] - lates[0] <= ASKEW[0];
            if (straight && highest <= s) || s >= self.track.length() {
                least.push(s);
                most.push(highest.max(s));
                break;
            }
            let (low, high) = along(s, lates);
            highest = highest.max(high);
            least.push(low);
            most.push(highest);
        }
        for entry in (1..least.len()).rev() {
            least[entry - 1] = least[entry - 1].min(least[entry]);
            if entry <= before {
                most[entry - 1] = most[entry - 1].min(most[entry]);
            }
        }
        // A nose a few degrees off gets across a bend a little sooner or later.
        for entry in 1..most.len() {
            if most[entry] - most[entry - 1] > CUTS_ACROSS {
                most[entry - 1] = most[entry];
            }
        }
        for entry in (1..least.len()).rev() {
            if least[entry] - least[entry - 1] > CUTS_ACROSS {
                least[entry] = least[entry - 1];
            }
        }
        Joining { first, least, most }
    }

    /// `ground(point)` is the height under a point near it, or None. It is
    /// asked for the four wheels, and not at all while the vehicle stands.
    /// `elapsed` is cut to 100 ms. Error: "no_ground_under_vehicle"; nothing
    /// moves then, and it sets off again from standing. Three wheels on the
    /// ground carry the fourth.
    pub(crate) fn step(
        &mut self,
        allowed: Allowed,
        elapsed: Duration,
        ground: impl FnMut([f64; 3]) -> Option<f64>,
    ) -> Result<Moved, &'static str> {
        let seconds = elapsed.min(LONGEST_TICK).as_secs_f64();
        let before = self.now;
        let mut next = before;
        let pieces = (seconds / PIECE_S).ceil();
        for _ in 0..pieces as usize {
            let went_back = next.back.is_some();
            self.advance(&mut next, allowed, seconds / pieces);
            if went_back && next.back.is_none() {
                break; // It stands for the rest of this step.
            }
        }
        if (next.s != before.s || !next.settled)
            && let Err(reason) = self.stand_on_ground(&mut next, seconds, ground)
        {
            self.now.speed = 0.;
            return Err(reason);
        }
        self.now = next;
        let moving = next.speed > 0.;
        let brake = moving && next.speed < before.speed - 0.5 * seconds;
        Ok(Moved {
            pose: next.pose,
            speed: next.speed,
            throttle: match (moving && !brake, next.backwards) {
                (false, _) => 0.,
                (true, false) => -1.,
                (true, true) => 1.,
            },
            brake,
            arrived: !moving
                && next.settled
                && next.back.is_none()
                && self.end() - next.s < STOPS_SHORT + WORTH_MOVING,
        })
    }

    /// Go back this many metres along the line, then stand. It brakes first if
    /// it moves, goes at walking pace and no farther than the start of the
    /// line; the step after it stands goes forwards again as far as allowed.
    pub(crate) fn back_up(&mut self, metres: f64) {
        self.now.back = if metres > 0. {
            Some(metres)
        } else {
            self.now.backwards.then_some(0.)
        };
    }

    /// Whether it goes back, or is about to.
    pub(crate) fn backs(&self) -> bool {
        self.now.back.is_some()
    }

    /// How far it can go back over ground it has come over, or that the line
    /// leads over.
    pub(crate) fn room_behind(&self) -> f64 {
        if self.off[0].hypot(self.off[2]) <= AT_END {
            self.now.s
        } else {
            (self.now.s - self.from).max(0.)
        }
    }

    /// The body (as `outline` gives it) in one place after another on its way
    /// over to the line, until it is a length of its own past where it joins it,
    /// with its nose the right way: the nose comes round a little later than the
    /// way. No corner moves more than `most` metres from one to the next. That is
    /// counted on the way itself: `outline` jumps by many metres where the way
    /// cuts across a bend.
    ///
    /// If it is to be `late`, a nose that is off comes round as at full speed,
    /// from which it has to brake first where the way bends off under it. Else it
    /// does as at the slowest it takes a corner; only in the first centimetres,
    /// while it sets off, it turns a little more for each metre. The real one is
    /// between the two: no part of the body gets more than about half a metre
    /// outside all these places and those it has on the line itself. The last is
    /// `None` if the vehicle would have to turn on the spot.
    pub(crate) fn way_over(
        &self,
        late: bool,
        most: f64,
    ) -> impl Iterator<Item = Option<[[f64; 2]; 4]>> {
        const LEAST: f64 = 0.01;
        let from = self.now.s;
        let joined = self.from + self.off[0].hypot(self.off[2]) * self.run_in;
        let until = joined + 2. * self.body.half_length;
        let off = wrap(self.now.facing - self.facing(from));
        let first = Some(Some((from, off, 0., self.body_with(from, self.now.facing))));
        let places = std::iter::successors(first, move |last| {
            let (s, off, speed, body): (f64, f64, f64, _) = (*last)?;
            let mut far = if s < until {
                most.min(until - s)
            } else if off.abs() > ASKEW[0] {
                most
            } else {
                return None;
            };
            far = far.min(self.end() - s);
            if far < NO_ROOM {
                return None;
            }
            loop {
                let on = self.facing(s + far);
                // The nose keeps where it points while the way turns under it.
                let off = wrap(off - wrap(on - self.facing(s)));
                let braked = (speed.powi(2) - 2. * BRAKES * far).max(0.).sqrt();
                let speed = if late {
                    askew(off).max(braked)
                } else {
                    CORNER_MPS
                };
                let off = faded(off, turns_at(speed) * far);
                let next = self.body_with(s + far, on + off);
                let corners = body.iter().zip(&next);
                let moved = corners.map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
                let moved = moved.fold(0., f64::max);
                if moved <= most {
                    return Some(Some((s + far, off, speed, next)));
                }
                far *= 0.95 * most / moved;
                if far < LEAST {
                    return Some(None);
                }
            }
        });
        places.map(|place| place.map(|(.., body)| body))
    }

    /// How far along the line it is: its front less half its length. The front
    /// is at `along() + half_length`.
    ///
    /// While it comes over to the line from beside it, this is the least it can
    /// be. A stop that holds the vehicle always stays ahead of its front by this
    /// count, but the count isn't even: where its way cuts across a bend, the
    /// real front can be many metres farther along, and this can go up by many
    /// metres in one step. So a caller passes, in every step, the nearest closed
    /// gate from here to the end of the road, not only one near the vehicle.
    ///
    /// The real front can also be behind this: a little at a sharp corner, and in
    /// rare places on the way over to the line by metres. At the start of the
    /// line this is below 0 with the nose turned away.
    pub(crate) fn along(&self) -> f64 {
        self.joining.at_least(self.now.s)
    }

    pub(crate) fn speed(&self) -> f64 {
        self.now.speed
    }

    /// Metres needed to stop from the present speed, as `along()` counts them,
    /// and the 0.25 m it keeps from a stop. 0 while it stands on the line; while
    /// it comes over to it, also at rest, as far as its front can be ahead of
    /// what `along()` says, which is up to several metres at a bend.
    pub(crate) fn stopping_distance(&self) -> f64 {
        let (s, far) = (self.now.s, self.now.speed.powi(2) / (2. * BRAKES));
        let ahead = self.joining.at_most(s + far) - self.joining.at_least(s);
        if self.now.speed == 0. && ahead <= 0. {
            0.
        } else {
            ahead.max(far) + STOPS_SHORT
        }
    }

    /// The four corners of the body (x and z) at `s`, on the ground plane:
    /// front left, front right, rear right, rear left. Ahead of the vehicle
    /// this counts in how far it still has to come onto the line and turn.
    pub(crate) fn outline(&self, s: f64) -> [[f64; 2]; 4] {
        let along = self.along();
        let s = if (s - along).abs() < NO_ROOM {
            self.now.s
        } else if s > along {
            self.joining.way_to(s).max(self.now.s)
        } else {
            self.joining.way_to(s).min(self.now.s)
        };
        let late = wrap(self.now.facing - self.facing(self.now.s));
        let turned = (s - self.now.s).abs() * TURNS_PER_METRE;
        self.body_with(s, self.facing(s) + faded(late, turned))
    }

    /// The four corners of the body when it is this far on its way and faces so.
    fn body_with(&self, s: f64, facing: f64) -> [[f64; 2]; 4] {
        let middle = self.path(s);
        CORNERS.map(|(left, front)| {
            let [x, z] = level_offset(
                facing,
                left * self.body.half_width,
                front * self.body.half_length,
            );
            [middle[0] + x, middle[2] + z]
        })
    }

    pub(crate) fn track(&self) -> &Arc<Track> {
        &self.track
    }

    /// Whether a body in this pose is turned too far from the line to begin `s`
    /// along it.
    pub(crate) fn faces_away(track: &Track, body: Body, pose: Pose, s: f64) -> bool {
        let (facing, ..) = angles(pose.rotation.map(f64::from));
        let at = [pose.position.x, pose.position.y, pose.position.z].map(f64::from);
        faces_away(track, FACING * body.half_length, facing, s, at)
    }

    /// How far on its way it is when its front is at the line's end.
    fn end(&self) -> f64 {
        (self.track.length() - self.body.half_length).max(0.)
    }

    /// The ground point it drives over at `s`: the line, and before it has run
    /// in, what is left of the way over to it. That way keeps its direction in
    /// the world, so a bend in the line doesn't swing the vehicle round.
    fn path(&self, s: f64) -> [f64; 3] {
        let line = self.track.at(s);
        let driven = (s - self.from).abs() / self.run_in;
        let far = self.off[0].hypot(self.off[2]);
        let left = if far > 0. {
            (1. - driven / far).max(0.)
        } else {
            0.
        };
        // From far off the ground between is at neither height for long.
        let up = if far > FAR_OFF {
            self.off[1] * left
        } else {
            faded(self.off[1], driven)
        };
        [
            line[0] + self.off[0] * left,
            line[1] + up,
            line[2] + self.off[2] * left,
        ]
    }

    /// The facing its way asks for at `s`.
    fn facing(&self, s: f64) -> f64 {
        facing_between(|s| self.path(s), s, FACING * self.body.half_length)
    }

    /// The square of the speed the line allows at `s`.
    fn limit(&self, s: f64) -> f64 {
        let cell = (s / GRID).max(0.);
        let last = self.limits.len() - 1;
        let (from, to) = ((cell as usize).min(last), (cell as usize + 1).min(last));
        self.limits[from] + (self.limits[to] - self.limits[from]) * cell.fract()
    }

    /// Speed, distance and facing after `seconds`.
    fn advance(&self, now: &mut State, allowed: Allowed, seconds: f64) {
        let top = allowed.top_speed.max(0.); // Not a number: nothing is allowed.
        let speed = now.speed;
        now.backwards |= speed == 0. && now.back.is_some();
        let left = now.back.unwrap_or(0.);
        let (next, far) = if now.backwards {
            let room = left.min(now.s);
            let late = wrap(self.facing(now.s) - now.facing);
            let top = top
                .min(WALKING_MPS)
                .min(askew(late))
                .min(self.limit(now.s).sqrt());
            advance(speed, top, room, seconds, |_, _| true)
        } else {
            let stop = match allowed.stop_at {
                Some(stop) if stop.is_nan() => f64::NEG_INFINITY,
                Some(stop) if stop >= self.track.length() - NO_ROOM => f64::INFINITY,
                // As good as the end: near enough to arrive, and short of the stop.
                Some(stop) if stop >= self.track.length() - WORTH_MOVING => {
                    self.end() - STOPS_SHORT
                }
                Some(stop) => {
                    let short = stop - STOPS_SHORT - self.body.half_length;
                    self.joining.way_before(short)
                }
                None => f64::INFINITY,
            };
            let room = self.end().min(stop) - now.s;
            let late = wrap(self.facing(now.s) - now.facing);
            let top = if now.back.is_some() || (speed == 0. && room < WORTH_MOVING) {
                0.
            } else {
                top.min(CRUISE_MPS).min(askew(late))
            };
            advance(speed, top, room, seconds, |far, next| {
                next * next <= self.limit(now.s + far)
            })
        };
        let way = if now.backwards { -1. } else { 1. };
        // Running in makes the way longer, not the vehicle faster.
        let (a, b) = (self.path(now.s), self.path(now.s + way * far));
        let covered = (b[0] - a[0]).hypot(b[2] - a[2]);
        let far = if covered > far && far > 0. {
            far * far / covered
        } else {
            far
        };
        let stood = now.s;
        now.speed = next;
        now.s = (now.s + way * far).max(0.);
        if now.s != stood {
            let speed = (speed + next) / 2.;
            let turns = (speed.max(1.) * TURNS_PER_METRE).min(SIDEWAYS / speed) * seconds;
            let late = wrap(self.facing(now.s) - now.facing);
            now.facing = wrap(now.facing + late.clamp(-turns, turns));
        }
        if now.backwards {
            let left = (left - far).max(0.);
            now.backwards = next > 0. || (left.min(now.s) > NO_ROOM);
            now.back = now.backwards.then_some(left);
        }
    }

    /// Pitch, roll and height from the ground under the wheels, and the pose.
    fn stand_on_ground(
        &self,
        now: &mut State,
        seconds: f64,
        mut ground: impl FnMut([f64; 3]) -> Option<f64>,
    ) -> Result<(), &'static str> {
        let (wide, long) = (
            WHEELS * self.body.half_width,
            WHEELS * self.body.half_length,
        );
        let middle = self.path(now.s);
        let wheels = CORNERS.map(|(left, front)| {
            let [x, z] = level_offset(now.facing, left * wide, front * long);
            let about = self.path(now.s + front * long)[1];
            ground([middle[0] + x, about, middle[2] + z])
                .filter(|height| (height - about).abs() <= LEVEL)
        });
        // Opposite corners of a flat piece of ground add up to the same.
        let [fl, fr, rr, rl] = match wheels {
            [Some(a), Some(b), Some(c), Some(d)] => [a, b, c, d],
            [None, Some(b), Some(c), Some(d)] => [b + d - c, b, c, d],
            [Some(a), None, Some(c), Some(d)] => [a, a + c - d, c, d],
            [Some(a), Some(b), None, Some(d)] => [a, b, b + d - a, d],
            [Some(a), Some(b), Some(c), None] => [a, b, c, a + c - b],
            _ => return Err("no_ground_under_vehicle"),
        };
        let rise = (fl + fr - rl - rr) / (4. * long);
        let pitch = rise.atan();
        let roll = ((fl + rl - fr - rr) / (4. * wide) * pitch.cos()).atan();
        let height = (fl + fr + rr + rl) / 4. + self.body.clearance;
        let lift = *now.lift.get_or_insert(now.height - height);
        let height = height + faded(lift, (now.s - self.from).abs() / self.run_in);

        let lean = LEANS * seconds;
        now.pitch = towards(now.pitch, pitch, lean);
        now.roll = towards(now.roll, roll, lean);
        now.height = towards(now.height, height, LIFTS * seconds);
        now.settled = (now.pitch, now.roll, now.height) == (pitch, roll, height);
        now.pose = Pose {
            position: CharacterPosition {
                x: middle[0] as f32,
                y: now.height as f32,
                z: middle[2] as f32,
            },
            rotation: rotation(now.facing, now.pitch, now.roll, now.pose.rotation),
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "vehicle_driving_tests.rs"]
mod tests;
