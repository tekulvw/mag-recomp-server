//! One vehicle on synthetic lines and ground. The checks measure the poses a
//! client would be sent: where the nose, the wheels and the front are, and how
//! much each changes from one step to the next.
use super::*;
use std::f64::consts::PI;

const BODY: Body = Body {
    half_width: 1.8,
    half_length: 3.8,
    clearance: 0.5,
};
const TICK: Duration = Duration::from_millis(50);
const FREE: Allowed = Allowed {
    stop_at: None,
    top_speed: CRUISE_MPS,
};

fn stop(at: f64) -> Allowed {
    Allowed {
        stop_at: Some(at),
        ..FREE
    }
}
fn track(points: &[[f64; 3]]) -> Arc<Track> {
    Arc::new(Track::new(points.into()).unwrap())
}
/// Points every 3 m northwards (+z) from (200, 20, 100).
fn straight(length: f64) -> Vec<[f64; 3]> {
    (0..=(length / 3.) as usize)
        .map(|i| [200., 20., 100. + 3. * i as f64])
        .collect()
}
/// A level pose with the server's own rotation for a facing.
fn standing(x: f64, y: f64, z: f64, yaw_deg: f32) -> Pose {
    let request = crate::dev_placement::parse(&format!(
        r#"{{"id":"a","player":1,"position":[1,1,1],"yaw_deg":{yaw_deg}}}"#
    ))
    .unwrap()
    .remove(0)
    .unwrap();
    Pose {
        position: CharacterPosition {
            x: x as f32,
            y: (y + BODY.clearance) as f32,
            z: z as f32,
        },
        rotation: request.rotation().unwrap(),
    }
}
fn begin(points: &[[f64; 3]], yaw_deg: f32) -> Drive {
    let [x, y, z] = points[0];
    Drive::start(track(points), BODY, standing(x, y, z, yaw_deg)).unwrap()
}
/// A vector of the vehicle's own frame in the world, by the server's own rotation.
fn turned(pose: Pose, local: [f64; 3]) -> [f64; 3] {
    crate::vehicle_exit::BunkerTransform {
        position: pose.position,
        rotation_xyzw: pose.rotation,
    }
    .rotate(local.map(|v| v as f32))
    .map(f64::from)
}
fn nose(pose: Pose) -> [f64; 3] {
    turned(pose, [0., 0., 1.])
}
fn place(pose: Pose) -> [f64; 3] {
    [pose.position.x, pose.position.y, pose.position.z].map(f64::from)
}
fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn size(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn degrees_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    (dot(a, b) / size(a) / size(b))
        .clamp(-1., 1.)
        .acos()
        .to_degrees()
}
/// Compass facing, nose up and left side up, in degrees.
fn attitude(pose: Pose) -> [f64; 3] {
    let (nose, left) = (nose(pose), turned(pose, [1., 0., 0.]));
    [
        nose[0].atan2(nose[2]).to_degrees(),
        nose[1].clamp(-1., 1.).asin().to_degrees(),
        left[1].clamp(-1., 1.).asin().to_degrees(),
    ]
}
fn turn_between(a: f64, b: f64) -> f64 {
    ((b - a + 540.).rem_euclid(360.) - 180.).abs()
}

/// The largest changes from one pose to the next.
#[derive(Debug, Default)]
struct Largest {
    metres: f64,
    height: f64,
    yaw: f64,
    pitch: f64,
    roll: f64,
    /// Radians a second turned beyond what the speed allows.
    beyond: f64,
}
/// The most it may turn in a second: for each metre a fifth of a radian, as at
/// 1 m/s when slower, and never more than 3 m/s2 sideways.
fn may_turn(speed: f64) -> f64 {
    (speed.max(1.) / 5.).min(3. / speed.max(1e-9))
}
impl Largest {
    fn take(&mut self, before: Pose, after: Pose) {
        let moved = minus(place(after), place(before));
        let (a, b) = (attitude(before), attitude(after));
        self.metres = self.metres.max(size(moved));
        self.height = self.height.max(moved[1].abs());
        self.yaw = self.yaw.max(turn_between(a[0], b[0]));
        self.pitch = self.pitch.max((a[1] - b[1]).abs());
        self.roll = self.roll.max((a[2] - b[2]).abs());
        // A client may blend the four numbers as they come.
        let same_way: f32 = before
            .rotation
            .iter()
            .zip(after.rotation)
            .map(|(a, b)| a * b)
            .sum();
        assert!(same_way > 0.99, "the rotation changed sign or jumped");
    }
    fn of(from: Pose, steps: &[Moved]) -> Self {
        let (mut largest, mut before) = (Self::default(), from);
        let mut speed = 0.;
        for step in steps {
            largest.take(before, step.pose);
            largest.turn(before, step.pose, (speed + step.speed) / 2., 0.05);
            (before, speed) = (step.pose, step.speed);
        }
        largest
    }
    /// Counts what one step of `seconds` turned beyond the rule.
    fn turn(&mut self, before: Pose, after: Pose, speed: f64, seconds: f64) {
        let turned = turn_between(attitude(before)[0], attitude(after)[0]).to_radians();
        self.beyond = self.beyond.max(turned / seconds - may_turn(speed));
    }
    /// What a client may see within one tick.
    fn assert_smooth(&self) {
        assert!(self.metres <= 0.5, "{self:?}");
        assert!(self.height <= 0.21, "{self:?}");
        assert!(self.yaw <= 3. && self.beyond < 1e-3, "{self:?}");
        assert!(self.pitch <= 2.05 && self.roll <= 2.05, "{self:?}");
    }
}

/// Steps until it arrives, each tick with what `allowed` says at that moment.
fn until_arrival(
    drive: &mut Drive,
    mut allowed: impl FnMut(&Drive) -> Allowed,
    mut ground: impl FnMut([f64; 3]) -> Option<f64>,
) -> Vec<Moved> {
    let mut steps = Vec::new();
    while !steps.last().is_some_and(|step: &Moved| step.arrived) {
        assert!(steps.len() < 20_000, "it never arrives");
        let now = allowed(drive);
        steps.push(drive.step(now, TICK, &mut ground).unwrap());
    }
    steps
}
fn flat(height: f64) -> impl FnMut([f64; 3]) -> Option<f64> {
    move |_| Some(height)
}

#[test]
fn it_covers_a_straight_road_at_cruise_and_stops_at_the_end() {
    let points = straight(300.);
    let mut drive = begin(&points, 0.);
    assert_eq!(drive.track().length(), 300.);
    let from = standing(200., 20., 100., 0.);
    let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
    let seconds = steps.len() as f64 * 0.05;
    assert!((33. ..=45.).contains(&seconds), "{seconds} s");
    assert!(steps.iter().all(|step| step.speed <= 9.0));
    assert!(steps.iter().any(|step| step.speed == 9.0));
    let mut before = 0.;
    for step in &steps {
        let change = (step.speed - before) / 0.05;
        assert!((-4.001..=2.501).contains(&change), "{change} m/s2");
        before = step.speed;
    }
    Largest::of(from, &steps).assert_smooth();
    let last = steps.last().unwrap();
    assert_eq!((last.speed, last.throttle, last.brake), (0., 0., false));
    let front = f64::from(last.pose.position.z) + BODY.half_length;
    assert!((399.5..400.0001).contains(&front), "{front}");
    // It stays there, and goes on saying so.
    let again = drive.step(FREE, TICK, flat(20.)).unwrap();
    assert_eq!(again, *last);
}

/// 60 m north, a left bend of `radius` through `degrees` in short pieces, 60 m on.
fn bend(radius: f64, degrees: f64, piece: f64) -> Vec<[f64; 3]> {
    let mut points: Vec<_> = (0..20).map(|i| [300., 20., 100. + 3. * i as f64]).collect();
    let total = degrees.to_radians();
    let pieces = (radius * total / piece).ceil() as usize;
    for i in 0..=pieces {
        let a = total * i as f64 / pieces as f64;
        points.push([300. + radius * (1. - a.cos()), 20., 160. + radius * a.sin()]);
    }
    let [x, _, z] = *points.last().unwrap();
    points.extend((1..=20).map(|i| {
        let d = 3. * i as f64;
        [x + d * total.sin(), 20., z + d * total.cos()]
    }));
    points
}

#[test]
fn it_slows_before_a_bend_and_not_in_it() {
    let points = bend(6., 120., 0.5);
    let mut drive = begin(&points, 0.);
    let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
    Largest::of(standing(300., 20., 100., 0.), &steps).assert_smooth();
    // The arc turns round (306, 160).
    let in_bend = |step: &&Moved| {
        let [x, _, z] = place(step.pose);
        z > 160. && (x - 306.).atan2(z - 160.).to_degrees() < 30.
    };
    let bend: Vec<_> = steps.iter().filter(in_bend).collect();
    assert!(bend.len() > 30);
    for step in &bend {
        assert!(step.speed * step.speed / 6. <= 3.1, "{}", step.speed);
        assert!(step.speed > 3.5, "needlessly slow: {}", step.speed);
        let [x, _, z] = place(step.pose);
        assert!(((x - 306.).hypot(z - 160.) - 6.).abs() < 0.02);
    }
    let entry = steps.iter().position(|s| s.pose.position.z > 160.).unwrap();
    assert!(steps[..entry].iter().any(|s| s.speed > 8.9));
    assert!(steps[entry - 1].speed <= 4.3, "it brakes before the bend");
    assert!(steps.last().unwrap().arrived);
}

/// Height of a road that is level, rises at 20 degrees for 60 m, and is level.
fn ramp(z: f64) -> f64 {
    20. + (z - 160.).clamp(0., 60.) * 20f64.to_radians().tan()
}
/// The gaps between the four wheels' lowest points and the ground.
fn wheel_gaps(pose: Pose, ground: impl Fn(f64, f64) -> f64) -> [f64; 4] {
    [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(left, front)| {
        let local = [
            left * 0.8 * BODY.half_width,
            -BODY.clearance,
            front * 0.8 * BODY.half_length,
        ];
        let offset = turned(pose, local);
        let at: [f64; 3] = std::array::from_fn(|i| place(pose)[i] + offset[i]);
        at[1] - ground(at[0], at[2])
    })
}

#[test]
fn it_slows_on_a_slope_and_leans_with_the_ground() {
    for uphill in [true, false] {
        let mut points: Vec<_> = (0..=60)
            .map(|i| 100. + 3. * i as f64)
            .map(|z| [200., ramp(z), z])
            .collect();
        let yaw = if uphill {
            0.
        } else {
            points.reverse();
            180.
        };
        let mut drive = begin(&points, yaw);
        let from = standing(200., points[0][1], points[0][2], yaw);
        let steps = until_arrival(&mut drive, |_| FREE, |p| Some(ramp(p[2])));
        Largest::of(from, &steps).assert_smooth();
        assert!(steps.iter().any(|s| s.speed == 9.0));
        let on_ramp: Vec<_> = steps
            .iter()
            .filter(|s| (172. ..=208.).contains(&s.pose.position.z))
            .collect();
        assert!(on_ramp.len() > 50);
        for step in on_ramp {
            // Even fall from 9 m/s at 10 degrees to 5 m/s at 25 degrees.
            assert!(step.speed <= 6.34 && step.speed > 5.5, "{}", step.speed);
            let expected = if uphill { 20. } else { -20. };
            let [_, pitch, roll] = attitude(step.pose);
            assert!((pitch - expected).abs() < 1. && roll.abs() < 0.1);
            let gaps = wheel_gaps(step.pose, |_, z| ramp(z));
            assert!(gaps.iter().all(|gap| gap.abs() < 0.1), "{gaps:?}");
        }
    }
}

#[test]
fn it_leans_sideways_with_a_cross_slope() {
    // The west side (+x), left of a vehicle that drives north, is higher.
    let side = |x: f64| 20. + (x - 200.) * 12f64.to_radians().tan();
    let mut drive = begin(&straight(90.), 0.);
    let steps = until_arrival(&mut drive, |_| FREE, |p| Some(side(p[0])));
    Largest::of(standing(200., 20., 100., 0.), &steps).assert_smooth();
    let last = steps.last().unwrap().pose;
    let [yaw, pitch, roll] = attitude(last);
    assert!(yaw.abs() < 0.1 && pitch.abs() < 0.1 && (roll - 12.).abs() < 0.1);
    let gaps = wheel_gaps(last, |x, _| side(x));
    assert!(gaps.iter().all(|gap| gap.abs() < 0.1), "{gaps:?}");
}

#[test]
fn the_nose_points_along_the_road_as_the_server_turns_vehicles() {
    // North, west, south, east and between, in the degrees of a placement request.
    for facing in [0., 45., 90., 180., 270., 359.] {
        let a = f64::from(facing).to_radians();
        let points: Vec<_> = (0..30)
            .map(|i| 3. * i as f64)
            .map(|d| [400. + d * a.sin(), 20., 400. + d * a.cos()])
            .collect();
        let from = standing(400., 20., 400., facing);
        let mut drive = Drive::start(track(&points), BODY, from).unwrap();
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        let last = steps.last().unwrap().pose;
        for (got, wanted) in last.rotation.iter().zip(from.rotation) {
            assert!((got - wanted).abs() < 1e-4, "{facing}: {last:?}");
        }
        let travelled = minus(place(last), place(from));
        assert!(degrees_between(nose(last), travelled) < 0.1);
        // A client's own driver sends -1 for forwards.
        assert!(steps[5].throttle == -1. && !steps[5].brake);
    }
}

#[test]
fn a_stop_ahead_is_kept_to_from_full_speed_and_released_again() {
    let points = straight(300.);
    let mut drive = begin(&points, 0.);
    while drive.speed() < 9. {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    let front = |drive: &Drive| drive.along() + BODY.half_length;
    let line = front(&drive) + 25.;
    let mut braked = false;
    for _ in 0..200 {
        let step = drive.step(stop(line), TICK, flat(20.)).unwrap();
        assert!(f64::from(step.pose.position.z) - 100. + BODY.half_length <= line + 1e-4);
        assert!(!step.arrived);
        braked |= step.brake && step.throttle == 0.;
    }
    assert!(braked && drive.speed() == 0.);
    assert!(line - front(&drive) < 0.3, "it stops at the line");

    // Standing: the same pose each time, and no work.
    let held = drive.step(stop(line), TICK, |_| panic!("asked")).unwrap();
    for shift in [0., 0.03, -0.5, -20.] {
        let step = drive.step(stop(line + shift), TICK, |_| panic!("asked"));
        assert_eq!(step.unwrap(), held);
    }
    assert_eq!((held.speed, held.throttle, held.brake), (0., 0., false));

    let first = drive.step(FREE, TICK, flat(20.)).unwrap();
    assert!(first.speed > 0. && first.speed <= 0.126);
    assert!(until_arrival(&mut drive, |_| FREE, flat(20.)).len() > 100);
}

#[test]
fn a_stop_in_reach_is_never_passed_however_it_appears() {
    // Level and on a slope, at every speed, with ticks of any length, and with
    // the stop at the very end of the braking distance or anywhere beyond it.
    let mut points: Vec<_> = (0..=60).map(|i| 100. + 3. * i as f64).collect();
    let points: Vec<_> = points.drain(..).map(|z| [200., ramp(z), z]).collect();
    let ticks = [50, 1, 100, 7, 900, 33, 100, 51, 99];
    for offset in 0..90 {
        let mut drive = begin(&points, 0.);
        for i in 0..offset * 3 {
            let tick = Duration::from_millis(ticks[(offset + i) % ticks.len()]);
            drive.step(FREE, tick, |p| Some(ramp(p[2]))).unwrap();
        }
        // For a few ticks it is far off and comes closer; then, at once, it is
        // at the last point the vehicle can still hold.
        let mut line = f64::INFINITY;
        for i in 0..400 {
            let reach = drive.along() + BODY.half_length + drive.stopping_distance();
            if i <= offset % 5 {
                line = reach + 7. * (offset % 5 - i) as f64;
            }
            let tick = Duration::from_millis(ticks[(offset + i) % ticks.len()]);
            drive.step(stop(line), tick, |p| Some(ramp(p[2]))).unwrap();
            let past = drive.along() + BODY.half_length - line;
            assert!(past < 1e-6, "{past} m past, start {offset}, tick {i}");
        }
        let front = drive.along() + BODY.half_length;
        assert!(front > line - 0.36, "{} m short", line - front);
        assert_eq!(drive.speed(), 0.);
    }
}

#[test]
fn a_stop_too_near_brakes_as_hard_as_allowed_and_never_backs_up() {
    for behind in [2., -30.] {
        let mut drive = begin(&straight(300.), 0.);
        while drive.speed() < 9. {
            drive.step(FREE, TICK, flat(20.)).unwrap();
        }
        let from = drive.along();
        let line = from + BODY.half_length + behind;
        let (mut speed, mut along) = (9., from);
        while speed > 0. {
            let step = drive.step(stop(line), TICK, flat(20.)).unwrap();
            assert!((speed - step.speed - 0.2).abs() < 1e-9 || step.speed == 0.);
            assert!(step.brake || step.speed == 0.);
            assert!(drive.along() >= along);
            (speed, along) = (step.speed, drive.along());
        }
        // 9 m/s at 4 m/s2.
        assert!((along - from - 10.125).abs() < 0.01, "{}", along - from);
        for _ in 0..40 {
            drive.step(stop(line), TICK, flat(20.)).unwrap();
        }
        assert_eq!(drive.along(), along);
    }
}

#[test]
fn a_lower_top_speed_is_braked_down_to_and_nothing_strange_moves_it() {
    let mut drive = begin(&straight(300.), 0.);
    while drive.speed() < 9. {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    let top = |top_speed| Allowed {
        stop_at: None,
        top_speed,
    };
    let step = drive.step(top(WALKING_MPS), TICK, flat(20.)).unwrap();
    assert!((step.speed - 8.8).abs() < 1e-9 && step.brake);
    for _ in 0..60 {
        drive.step(top(WALKING_MPS), TICK, flat(20.)).unwrap();
    }
    assert_eq!(drive.speed(), WALKING_MPS);
    for _ in 0..60 {
        drive.step(top(CREEP_MPS), TICK, flat(20.)).unwrap();
    }
    assert_eq!(drive.speed(), CREEP_MPS);
    for strange in [0., -3., f64::NAN] {
        for _ in 0..20 {
            drive.step(top(strange), TICK, flat(20.)).unwrap();
        }
        assert_eq!(drive.speed(), 0.);
    }
    // No faster than cruise, whatever is allowed, and no stop it cannot read.
    for _ in 0..200 {
        let step = drive.step(top(f64::INFINITY), TICK, flat(20.)).unwrap();
        assert!(step.speed <= CRUISE_MPS);
    }
    for _ in 0..100 {
        drive.step(stop(f64::NAN), TICK, flat(20.)).unwrap();
    }
    assert_eq!(drive.speed(), 0.);
}

#[test]
fn a_slow_tick_moves_it_no_farther_than_two_ticks_would() {
    let points = bend(6., 120., 0.5);
    let mut drive = begin(&points, 0.);
    for _ in 0..400 {
        let (mut slow, mut quick) = (drive.clone(), drive.clone());
        let slow_step = slow
            .step(FREE, Duration::from_millis(900), flat(20.))
            .unwrap();
        quick.step(FREE, TICK, flat(20.)).unwrap();
        let quick_step = quick.step(FREE, TICK, flat(20.)).unwrap();
        assert!(slow.along() - drive.along() <= 0.9 + 1e-9);
        assert!((slow.along() - quick.along()).abs() < 1e-9);
        assert!((slow_step.speed - quick_step.speed).abs() < 1e-9);
        let apart = degrees_between(nose(slow_step.pose), nose(quick_step.pose));
        assert!(apart < 0.05, "{apart}");
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    let before = drive.along();
    drive.step(FREE, Duration::ZERO, flat(20.)).unwrap();
    assert_eq!(drive.along(), before);
}

#[test]
fn the_wheels_stay_on_a_bridge() {
    // The road is level; from z 130 to 190 it is a deck 3 m wide, 6 m above a
    // stream bed. Ground answers as a cast would: the surface nearest the height
    // it is asked about.
    let on_deck = |z: f64| (130. ..190.).contains(&z);
    let ground = |[x, y, z]: [f64; 3], half_deck: f64| {
        if !on_deck(z) {
            return Some(20.);
        }
        let deck = (x - 200.).abs() < half_deck;
        Some(if deck && (y - 20.).abs() < (y - 14.).abs() {
            20.
        } else {
            14.
        })
    };
    let mut drive = begin(&straight(150.), 0.);
    let steps = until_arrival(&mut drive, |_| FREE, |p| ground(p, 3.));
    for step in &steps {
        assert!((f64::from(step.pose.position.y) - 20.5).abs() < 1e-3);
        assert!(attitude(step.pose)[1].abs() < 0.01);
    }
    // One wheel past the edge finds the bed: the other three carry it.
    let mut drive = begin(&straight(150.), 0.);
    let steps = until_arrival(
        &mut drive,
        |_| FREE,
        |p| {
            ground(p, if p[2] < 160. { 3. } else { 9. }).map(|h| {
                if p[0] > 201. && (150. ..153.).contains(&p[2]) {
                    14.
                } else {
                    h
                }
            })
        },
    );
    for step in &steps {
        assert!((f64::from(step.pose.position.y) - 20.5).abs() < 1e-3);
    }
    // With both left wheels over the edge it doesn't drive on.
    let mut drive = begin(&straight(150.), 0.);
    let mut refused = None;
    for _ in 0..600 {
        let step = drive.step(FREE, TICK, |p| ground([p[0] - 2., p[1], p[2]], 3.));
        if let Err(reason) = step {
            refused = Some(reason);
            break;
        }
    }
    assert_eq!(refused, Some("no_ground_under_vehicle"));
}

#[test]
fn without_ground_it_stands_still_and_says_so() {
    let mut drive = begin(&straight(150.), 0.);
    for _ in 0..100 {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    let before = drive.along();
    for nothing in [None, Some(f64::NAN), Some(12.)] {
        assert_eq!(
            drive.step(FREE, TICK, |_| nothing),
            Err("no_ground_under_vehicle")
        );
        assert_eq!((drive.along(), drive.speed()), (before, 0.));
    }
    assert_eq!(drive.stopping_distance(), 0.);
    let next = drive.step(FREE, TICK, flat(20.)).unwrap();
    assert!(next.speed > 0. && next.speed <= 0.126, "it starts gently");
    assert!(drive.along() - before < 0.01);
    until_arrival(&mut drive, |_| FREE, flat(20.));
}

#[test]
fn it_joins_from_the_side_and_part_way_and_refuses_from_too_far() {
    let points = straight(300.);
    // Its front is less far along with the nose off the road.
    for (x, facing, along) in [
        (205., 0., 31.),
        (188.5, 0., 31.),
        (195., 60., 29.1),
        (202., -95., 26.869),
        (225., 0., 31.),
        (171., 0., 31.),
    ] {
        // One metre sideways for so many along.
        let per = if f64::abs(x - 200.) > 12. { 2. } else { 5. };
        let from = standing(x, 20.4, 131., facing);
        let mut drive = Drive::start(track(&points), BODY, from).unwrap();
        let said = drive.along();
        assert!(
            (along - 0.05..=along + 1e-3).contains(&said),
            "{x} {facing} {said} {along}"
        );
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        Largest::of(from, &steps).assert_smooth();
        // Sideways no faster than that, then on the line for good.
        let mut before = place(from);
        for step in &steps {
            let now = place(step.pose);
            let (side, on) = (now[0] - before[0], now[2] - before[2]);
            assert!(side.abs() <= on / per + 1e-4, "{side} for {on}");
            // From far off the one step onto the line may be a hair longer.
            let cruise = if per < 5. { 0.452 } else { 0.4501 };
            assert!(side.hypot(on) <= cruise, "faster than cruise");
            // It started 0.4 m up, and comes down as gently.
            let down = before[1] - now[1];
            assert!((-1e-4..=on / per + 1e-4).contains(&down), "{down} for {on}");
            assert!((now[0] - 200.).abs() <= (before[0] - 200.).abs() + 1e-4);
            before = now;
        }
        let run_in = per * (x - 200.).abs();
        for step in &steps {
            if place(step.pose)[2] > 131. + run_in + 0.1 {
                assert!((place(step.pose)[0] - 200.).abs() < 1e-3);
            }
            if place(step.pose)[2] > 131. + run_in + 15. {
                assert!(attitude(step.pose)[0].abs() < 0.1);
            }
        }
        let height = steps.last().unwrap().pose.position.y;
        assert!((height - 20.5).abs() < 1e-3);
    }
    let refused = |x, y, z, facing| {
        Drive::start(track(&points), BODY, standing(x, y, z, facing)).unwrap_err()
    };
    assert_eq!(refused(230.5, 20., 131., 0.), "vehicle_too_far_from_route");
    assert_eq!(refused(200., 20., 69., 0.), "vehicle_too_far_from_route");
    // Right below the road, not on it.
    assert_eq!(refused(200., 14., 131., 0.), "vehicle_too_far_from_route");
    for facing in [101., -101., 180.] {
        assert_eq!(
            refused(200., 20., 131., facing),
            "vehicle_faces_away_from_route"
        );
    }
}

#[test]
fn a_vehicle_parked_across_the_start_turns_in_slowly() {
    for facing in [45., 90., -135., 180.] {
        let from = standing(200.5, 20., 98., facing);
        let mut drive = Drive::start(track(&straight(150.)), BODY, from).unwrap();
        // Not a hair before it may move.
        for _ in 0..40 {
            let held = drive.step(stop(0.), TICK, |_| panic!("asked"));
            assert_eq!(held.unwrap().pose, from);
        }
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        Largest::of(from, &steps).assert_smooth();
        let straightened = steps
            .iter()
            .find(|step| attitude(step.pose)[0].abs() < 10.)
            .unwrap();
        for step in &steps {
            if attitude(step.pose)[0].abs() > 50. {
                assert!(step.speed <= 1., "{} m/s sideways", step.speed);
            }
        }
        assert!(place(straightened.pose)[2] < 114.);
    }
}

#[test]
fn a_sharp_corner_is_crept_round_with_the_nose_on_the_road() {
    // A right angle; the same cut into pieces of 0.4 m; a line that doubles back.
    let corner = |piece: f64, degrees: f64| {
        let a = f64::to_radians(degrees);
        let count = (60. / piece) as usize;
        let mut points: Vec<_> = (0..count)
            .map(|i| [300., 20., 240. + piece * i as f64])
            .collect();
        points.extend((0..=count).map(|i| {
            let d = piece * i as f64;
            [300. + d * a.sin(), 20., 300. + d * a.cos()]
        }));
        points
    };
    for (points, right_angle) in [
        (corner(3., 90.), true),
        (corner(0.4, 90.), true),
        (corner(3., 180.), false),
    ] {
        let mut drive = begin(&points, 0.);
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        Largest::of(standing(300., 20., 240., 0.), &steps).assert_smooth();
        assert!(steps.iter().any(|step| step.speed > 8.9));
        if !right_angle {
            continue;
        }
        for step in &steps {
            let [x, _, z] = place(step.pose);
            // On one of the two legs, never across the corner.
            assert!((x - 300.).abs() < 1e-3 || (z - 300.).abs() < 1e-3);
            // The axles' middle points on the two legs give the facing.
            let short = 300. - z;
            if x < 300.001 && (0. ..2.28).contains(&short) {
                let wanted = (2.28 - short).atan2(2.28 + short).to_degrees();
                let off = turn_between(attitude(step.pose)[0], wanted);
                assert!(off < 6., "{off} degrees off the road");
                assert!(step.speed < 1.5);
            }
        }
    }
}

#[test]
fn it_backs_up_and_drives_on() {
    let mut drive = begin(&straight(150.), 0.);
    for _ in 0..100 {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    assert_eq!(drive.speed(), 9.);
    drive.back_up(6.);
    let mut stood = drive.along();
    let mut before = drive.speed();
    while drive.speed() > 0. {
        let step = drive.step(FREE, TICK, flat(20.)).unwrap();
        assert!((0. ..=0.2 + 1e-9).contains(&(before - step.speed)));
        (before, stood) = (step.speed, drive.along());
    }
    let (mut lowest, mut last) = (stood, drive.along());
    let mut backwards = 0;
    loop {
        let step = drive.step(FREE, TICK, flat(20.)).unwrap();
        if step.speed == 0. {
            assert_eq!((step.throttle, step.brake), (0., false));
            break;
        }
        assert!(drive.along() < last, "it goes on forwards");
        assert!(step.speed <= WALKING_MPS);
        assert!(step.throttle >= 0. && attitude(step.pose)[0].abs() < 0.01);
        backwards += usize::from(step.throttle == 1.);
        last = drive.along();
        lowest = lowest.min(last);
    }
    assert!(backwards > 20);
    assert!(
        (stood - drive.along() - 6.).abs() < 1e-6,
        "{}",
        stood - lowest
    );
    // Then it goes on as it may.
    let step = drive.step(FREE, TICK, flat(20.)).unwrap();
    assert!(step.speed > 0. && step.throttle == -1.);
    until_arrival(&mut drive, |_| FREE, flat(20.));

    // No farther than the start of the line, nor for a distance that is none.
    let mut drive = begin(&straight(150.), 0.);
    for _ in 0..20 {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    drive.back_up(50.);
    for _ in 0..200 {
        drive.step(stop(0.), TICK, flat(20.)).unwrap();
    }
    assert!(drive.along() < 1e-9 && drive.speed() == 0.);
    for none in [0., -5., f64::NAN] {
        drive.back_up(none);
        assert!(drive.step(FREE, TICK, flat(20.)).unwrap().throttle == -1.);
    }
}

#[test]
fn a_step_in_the_ground_does_not_throw_it() {
    // A ledge of 0.8 m across the road, which the line does not know.
    let ledge = |p: [f64; 3]| Some(if p[2] > 150. { 20.8 } else { 20. });
    let mut drive = begin(&straight(120.), 0.);
    let steps = until_arrival(&mut drive, |_| FREE, ledge);
    Largest::of(standing(200., 20., 100., 0.), &steps).assert_smooth();
    let last = steps.last().unwrap().pose;
    assert!((last.position.y - 21.3).abs() < 1e-3);
}

#[test]
fn it_settles_on_its_wheels_after_a_stop_on_uneven_ground() {
    let mut drive = begin(&straight(150.), 0.);
    // Its rear wheels reach ground that tips sideways just before it stops.
    let ground = |p: [f64; 3]| {
        let tilt = if p[2] > 139.1 { 25f64 } else { 0. };
        Some(20. + (p[0] - 200.) * tilt.to_radians().tan())
    };
    let mut steps = Vec::new();
    for _ in 0..400 {
        steps.push(drive.step(stop(46.25), TICK, ground).unwrap());
    }
    let stopped = steps.iter().find(|step| step.speed == 0.).unwrap();
    assert!(attitude(stopped.pose)[2] < 24., "it still leans over");
    Largest::of(standing(200., 20., 100., 0.), &steps).assert_smooth();
    let last = steps.last().unwrap().pose;
    assert!(
        (attitude(last)[2] - 25.).abs() < 0.1,
        "{:?}",
        attitude(last)
    );
    let held = drive.step(stop(46.25), TICK, |_| panic!("asked")).unwrap();
    assert_eq!(held.pose, last);
}

/// The corners of the body in a pose, as `Drive::outline` orders them.
fn body_of(pose: Pose) -> [[f64; 2]; 4] {
    [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(left, front)| {
        let offset = turned(pose, [left * BODY.half_width, 0., front * BODY.half_length]);
        [
            f64::from(pose.position.x) + offset[0],
            f64::from(pose.position.z) + offset[2],
        ]
    })
}
#[track_caller]
fn close(a: [[f64; 2]; 4], b: [[f64; 2]; 4], within: f64) {
    for (a, b) in a.iter().zip(b) {
        let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
        assert!(apart < within, "{a:?} {b:?}");
    }
}

#[test]
fn the_outline_is_the_body_on_its_way() {
    // It joins from the side, askew, and then takes a bend.
    let from = standing(303., 20., 110., 40.);
    let mut drive = Drive::start(track(&bend(8., 90., 0.5)), BODY, from).unwrap();
    close(drive.outline(drive.along()), body_of(from), 1e-3);
    // Front left first: west of the middle and north of the rear, facing north-west.
    let [front_left, front_right, rear_right, rear_left] = drive.outline(drive.along());
    assert!(front_left[1] > rear_left[1] && front_right[1] > rear_right[1]);
    assert!(front_left[0] > front_right[0] && rear_left[0] > rear_right[0]);
    let ahead: Vec<_> = (0..12)
        .map(|i| drive.along() + 5. * i as f64)
        .map(|s| (s, drive.outline(s)))
        .collect();
    for (s, foreseen) in ahead {
        while drive.along() < s {
            drive
                .step(FREE, Duration::from_millis(5), flat(20.))
                .unwrap();
        }
        // Its nose comes round a little slower than foreseen while it is far off.
        close(drive.outline(s), foreseen, 0.2);
        let moved = drive.step(FREE, Duration::ZERO, flat(20.)).unwrap();
        close(body_of(moved.pose), foreseen, 0.35);
    }
}

#[test]
fn one_million_short_steps_do_not_drift_from_the_line() {
    // 24 rounds of a 200-sided loop of 400 m, 1 ms a step.
    const SIDES: usize = 200;
    let turn = 2. * PI / SIDES as f64;
    let radius = 1. / (turn / 2.).sin();
    let at = |i: usize| {
        let a = turn * (i % SIDES) as f64;
        [500. + radius * a.cos(), 20., 500. + radius * a.sin()]
    };
    let points: Vec<_> = (0..=24 * SIDES).map(at).collect();
    let mut drive = begin(&points, 0.);
    // The distance of each side from the middle.
    let apothem = radius * (turn / 2.).cos();
    let (mut worst, mut seconds) = (0f64, 0.);
    for i in 0..1_000_000 {
        let step = drive
            .step(FREE, Duration::from_millis(1), flat(20.))
            .unwrap();
        seconds += 0.001;
        if i % 97 == 0 {
            let [x, _, z] = place(step.pose);
            let (x, z) = (x - 500., z - 500.);
            let side = (z.atan2(x) / turn).floor() + 0.5;
            let normal = side * turn;
            let off = (x * normal.cos() + z * normal.sin() - apothem).abs();
            worst = worst.max(off);
            assert!(step.speed <= 9.0);
        }
    }
    assert!(worst < 0.01, "{worst} m off the line");
    // As far as its speed says: 9 m/s after 3.6 s of speeding up.
    let far = 9. * (seconds - 3.6) + 16.2;
    assert!((drive.along() - far).abs() < 0.1, "{} {far}", drive.along());
}

#[test]
fn the_same_steps_give_the_same_poses() {
    let run = |copy_at: usize| {
        let mut drive = begin(&bend(9., 100., 0.7), 20.);
        let mut poses = Vec::new();
        for i in 0..500 {
            if i == copy_at {
                drive = drive.clone();
            }
            let tick = Duration::from_millis(1 + 37 * i as u64 % 120);
            let allowed = if i % 90 > 60 { stop(70.) } else { FREE };
            let ground = |p: [f64; 3]| Some(20. + (p[0] * 0.7).sin() * 0.1);
            poses.push(drive.step(allowed, tick, ground));
        }
        poses
    };
    assert_eq!(run(0), run(250));
}

#[test]
fn a_track_measures_along_the_ground_and_finds_the_nearest_point() {
    // 3-4-5 on the ground plane, with a rise that does not count, and a point twice.
    let line = track(&[
        [10., 0., 10.],
        [13., 9., 14.],
        [13., 9., 14.],
        [13., 9., 24.],
    ]);
    assert_eq!(line.length(), 15.);
    assert_eq!(line.at(2.5), [11.5, 4.5, 12.]);
    assert_eq!(line.at(-1.), [10., 0., 10.]);
    assert_eq!(line.at(99.), [13., 9., 24.]);
    assert_eq!(line.nearest([16., 9., 19.]), (10., 3.));
    assert_eq!(line.nearest([13., 9., 30.]), (15., 6.));
    // A road that crosses over itself: the level the point is on counts.
    let over = track(&[
        [50., 0., 0.],
        [50., 0., 100.],
        [90., 4., 100.],
        [90., 8., 50.],
        [10., 8., 50.],
    ]);
    assert_eq!(over.nearest([50., 0.2, 50.]), (50., 0.));
    assert_eq!(over.nearest([50., 8.2, 50.]), (230., 0.));

    for bad in [
        vec![],
        vec![[1., 1., 1.]],
        vec![[1., 1., 1.], [1., 5., 1.]],
        vec![[1., 1., 1.], [1., f64::NAN, 9.]],
    ] {
        assert!(Track::new(bad.into()).is_err());
    }
    let line = track(&straight(30.));
    let pose = standing(200., 20., 100., 0.);
    for body in [
        Body {
            half_length: 0.,
            ..BODY
        },
        Body {
            half_width: f64::NAN,
            ..BODY
        },
    ] {
        assert!(Drive::start(line.clone(), body, pose).is_err());
    }
    let broken = Pose {
        rotation: [0.; 4],
        ..pose
    };
    assert!(Drive::start(line, BODY, broken).is_err());
}

#[test]
fn a_line_shorter_than_the_body_is_already_driven() {
    let mut drive = begin(&[[200., 20., 100.], [200., 20., 102.]], 0.);
    let step = drive.step(FREE, TICK, flat(20.)).unwrap();
    assert!(step.arrived && step.speed == 0. && drive.along() == 0.);
}

/// Where a vehicle stands that is `left` metres to the left of the road, `along`
/// it, with its nose the way the road goes.
fn beside(line: &Track, along: f64, left: f64) -> Pose {
    let (here, back, ahead) = (line.at(along), line.at(along - 2.), line.at(along + 2.));
    let a = (ahead[0] - back[0]).atan2(ahead[2] - back[2]);
    let (x, z) = (here[0] + left * a.cos(), here[2] - left * a.sin());
    standing(x, here[1], z, a.to_degrees() as f32)
}
/// How many metres it may drive for each one across, from so far beside the line.
fn ways(left: f64) -> impl Iterator<Item = f64> {
    Drive::run_ins(left.abs()).iter().copied()
}
/// The same place with the nose turned `by` degrees from there.
fn turned_away(line: &Track, along: f64, left: f64, by: f64) -> Pose {
    let pose = beside(line, along, left);
    let [x, y, z] = place(pose);
    let facing = attitude(pose)[0] + by;
    standing(x, y - BODY.clearance, z, facing as f32)
}
/// How far along the road the middle of the body's front really is.
fn front_along(line: &Track, body: Body, pose: Pose) -> f64 {
    let nose = nose(pose);
    let at = place(pose);
    let front = std::array::from_fn(|i| at[i] + nose[i] * body.half_length);
    let below = [0., body.clearance, 0.];
    line.nearest(minus(front, below)).0
}
/// 13 or 20 m north, a right angle to the left (+x) or right, 100 m on.
fn corner_after(first: f64, way: f64) -> Vec<[f64; 3]> {
    let mut points = vec![[300., 20., 300. - first], [300., 20., 300.]];
    points.extend((1..=33).map(|i| [300. + way * 3. * i as f64, 20., 300.]));
    points
}

#[test]
fn its_real_front_keeps_to_a_stop_while_it_joins_round_a_bend() {
    for (first, way, left) in [
        (13., 1., 10.),
        (20., 1., 10.),
        (13., -1., -10.),
        (20., -1., -10.),
        (20., 1., -10.),
        (20., -1., 10.),
    ] {
        let line = track(&corner_after(first, way));
        let from = beside(&line, 0., left);
        let mut drive = Drive::start(line.clone(), BODY, from).unwrap();
        let gate = first + 15.;
        let foreseen = [2., 6., 16., 24.].map(|on| {
            let along = drive.along() + on;
            (along, drive.outline(along))
        });
        let mut seen = 0;
        let mut as_foreseen = |drive: &Drive| {
            while seen < foreseen.len() && drive.along() >= foreseen[seen].0 {
                close(foreseen[seen].1, drive.outline(drive.along()), 0.9);
                seen += 1;
            }
        };
        let mut steps = Vec::new();
        for _ in 0..600 {
            let step = drive.step(stop(gate), TICK, flat(20.)).unwrap();
            let front = front_along(&line, BODY, step.pose);
            assert!(front <= gate, "{} m past", front - gate);
            // What it says of itself is never ahead of what is so.
            let said = drive.along() + BODY.half_length;
            assert!(said <= front + 0.05, "{}", said - front);
            assert!(!step.arrived);
            // Its outline is where it is, and was foreseen before it set off.
            close(drive.outline(drive.along()), body_of(step.pose), 0.01);
            as_foreseen(&drive);
            steps.push(step);
        }
        assert_eq!(drive.speed(), 0.);
        let short = gate - front_along(&line, BODY, steps.last().unwrap().pose);
        assert!(short < 1.5, "{short} m short of the gate");
        let released = |drive: &Drive| {
            as_foreseen(drive);
            FREE
        };
        steps.extend(until_arrival(&mut drive, released, flat(20.)));
        assert_eq!(seen, 4);
        Largest::of(from, &steps).assert_smooth();
        let front = front_along(&line, BODY, steps.last().unwrap().pose);
        assert!((line.length() - front).abs() < 0.2);
    }
}

#[test]
fn a_start_that_cannot_join_before_the_end_is_refused() {
    let line = track(&straight(150.));
    for (left, per) in [(-11., 5.), (11., 5.), (4., 5.), (28., 2.)] {
        // One metre in so many, and the front stops at the end.
        let needs = per * f64::abs(left) + BODY.half_length;
        for room in [10., 0.7 * needs, needs - 3.] {
            let from = beside(&line, 150. - room, left);
            let got = Drive::start(line.clone(), BODY, from);
            if room < needs - 2.6 {
                assert_eq!(got.unwrap_err(), "vehicle_joins_route_too_late");
            }
        }
        let from = beside(&line, 150. - needs - 0.1, left);
        let mut drive = Drive::start(line.clone(), BODY, from).unwrap();
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        let [x, _, z] = place(steps.last().unwrap().pose);
        assert!((x - 200.).abs() < 0.05 && (z + BODY.half_length - 250.).abs() < 0.2);
    }
    // A stop at the very end is no reason not to be there.
    let from = beside(&line, 100., 2.);
    let mut drive = Drive::start(line.clone(), BODY, from).unwrap();
    until_arrival(&mut drive, |_| stop(150.), flat(20.));
    // Half a metre beside the end is there.
    let from = beside(&line, 150. - BODY.half_length, 0.4);
    let mut drive = Drive::start(line, BODY, from).unwrap();
    assert!(drive.step(FREE, TICK, flat(20.)).unwrap().arrived);
}

/// Numbers that look random and are the same each time.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, from: f64, to: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        from + (to - from) * ((self.0 >> 33) as f64 / f64::from(1u32 << 31))
    }
}
/// A road of straight pieces and bends of 5 m radius or more that never heads
/// back past where it came from.
fn made_up_road(dice: &mut Dice) -> Vec<[f64; 3]> {
    let (mut at, mut heading) = ([1000., 20., 1000.], 0f64);
    let mut points = vec![at];
    while points.len() < 70 {
        let turn = dice.roll(-1.4, 1.4) - heading;
        let pieces = ((turn.abs() * dice.roll(5., 25.) / 2.).ceil()).max(turn.abs() / 0.4);
        for i in 0..pieces as usize + dice.roll(0., 12.) as usize {
            if i < pieces as usize {
                heading += turn / pieces.floor();
            }
            at[0] += 2. * heading.sin();
            at[2] += 2. * heading.cos();
            points.push(at);
        }
    }
    points
}

/// What one start beside a road came to.
#[derive(Debug, Default)]
struct Joined {
    /// The farthest the real front went past a stop it could hold.
    past: f64,
    /// The most the vehicle's own word was ahead of its real front while it came
    /// over to the line, and on it.
    ahead: [f64; 2],
    /// The most it was behind, and the most it went up in one step.
    behind: f64,
    jump: f64,
    /// How far from the end the real front stood on arrival, and beside it.
    short: f64,
    beside: f64,
    largest: Largest,
}
/// Joins from beside the road with ticks of any length. Three stops appear on
/// the way, each at the last point it says it can hold or a little farther, and
/// each stands for a while.
fn join(
    line: &Arc<Track>,
    body: Body,
    from: Pose,
    run_in: f64,
    dice: &mut Dice,
) -> Result<Joined, &'static str> {
    let mut drive = Drive::start_by(line.clone(), body, from, Some(run_in))?;
    let mut joined = Joined::default();
    let (mut before, mut speed) = (from, 0.);
    let mut held: Option<f64> = None;
    let (mut change, mut stops) = (dice.roll(0., 120.) as usize, 0);
    for i in 0..20_000 {
        if i == change {
            held = match held {
                None if stops < 3 => {
                    stops += 1;
                    let least = drive.along() + body.half_length + drive.stopping_distance();
                    Some(least + dice.roll(-10., 15.).max(0.))
                }
                _ => None,
            };
            change = i + dice.roll(20., 160.) as usize;
        }
        let millis = [50, 50, 50, 7, 100, 33][dice.roll(0., 6.) as usize];
        let along = drive.along();
        let height = |p: [f64; 3]| {
            let (near, _) = line.nearest_between(p, [along - 30., along + 30.], LEVEL);
            Some(line.at(near)[1])
        };
        let allowed = Allowed {
            stop_at: held,
            ..FREE
        };
        let step = drive.step(allowed, Duration::from_millis(millis), height)?;
        joined.jump = joined.jump.max(drive.along() - along);
        let seconds = millis as f64 / 1000.;
        let middle = (speed + step.speed) / 2.;
        // The mean of a longer step hides its two pieces.
        if millis <= 50 {
            joined.largest.take(before, step.pose);
            joined.largest.turn(before, step.pose, middle, seconds);
        }
        let front = front_along(line, body, step.pose);
        joined.past = joined.past.max(front - held.unwrap_or(f64::INFINITY));
        let ahead = drive.along() + body.half_length - front;
        let table = &drive.joining;
        let joined_at = table.first + (table.least.len().max(2) - 2) as f64 * GRID;
        let on_line = usize::from(drive.now.s >= joined_at);
        joined.ahead[on_line] = joined.ahead[on_line].max(ahead);
        joined.behind = joined.behind.max(-ahead);
        (before, speed) = (step.pose, step.speed);
        if step.arrived {
            joined.short = line.length() - front;
            let end = line.at(line.length() - body.half_length);
            let [x, _, z] = minus(place(step.pose), end);
            joined.beside = x.hypot(z);
            return Ok(joined);
        }
    }
    panic!("it never arrives");
}

#[test]
fn joining_made_up_roads_keeps_every_rule() {
    let mut dice = Dice(7);
    let (mut worst, mut drives) = (Joined::default(), 0);
    for i in 0..1000 {
        let line = track(&made_up_road(&mut dice));
        let along = dice.roll(0., line.length() - 70.);
        let [near, far] = [[3., 11.9], [12.1, 29.9]][i % 2];
        let left = dice.roll(near, far) * dice.roll(-1., 1.).signum();
        // Every other one with the nose off the road, up to square to it.
        let turn = dice.roll(0., 1.).round() * dice.roll(-95., 95.);
        let from = turned_away(&line, along, left, turn);
        for run_in in ways(left) {
            let joined = match join(&line, BODY, from, run_in, &mut dice) {
                Ok(joined) => joined,
                // In a bend the nearest road may be another piece, near the end.
                Err(reason) => {
                    assert!(reason.starts_with("vehicle_"), "{reason}");
                    continue;
                }
            };
            joined.largest.assert_smooth();
            assert!(joined.past < 1e-3, "1 in {run_in} {joined:?}");
            assert!(joined.ahead[0] < 0.25, "1 in {run_in} {joined:?}");
            assert!(joined.ahead[1] <= 0.8, "1 in {run_in} {joined:?}");
            assert!(
                joined.short.abs() < 0.6 && joined.beside < 0.6,
                "1 in {run_in} {joined:?}"
            );
            worst.past = worst.past.max(joined.past);
            drives += 1;
        }
    }
    assert!(drives > 1800, "{drives}");
}

/// Drives with closed gates on the road and a caller that knows them all and in
/// every step asks for the nearest that it hasn't passed by the vehicle's own
/// word. Returns how far the real front got past the first gate ahead of it.
fn past_a_closed_gate(
    line: &Arc<Track>,
    body: Body,
    from: Pose,
    run_in: f64,
    gates: &[f64],
    steps: usize,
) -> Result<f64, &'static str> {
    let mut drive = Drive::start_by(line.clone(), body, from, Some(run_in))?;
    let front = front_along(line, body, from);
    let nearest = |front: f64| {
        let ahead = gates.iter().copied().filter(|gate| *gate >= front);
        ahead.fold(f64::INFINITY, f64::min)
    };
    let gate = nearest(front);
    let (mut past, mut stood) = (f64::NEG_INFINITY, 0);
    for i in 0..steps {
        let next = nearest(drive.along() + body.half_length);
        let along = drive.along();
        let height = |p: [f64; 3]| {
            let (near, _) = line.nearest_between(p, [along - 30., along + 30.], LEVEL);
            Some(line.at(near)[1])
        };
        let allowed = Allowed {
            stop_at: next.is_finite().then_some(next),
            ..FREE
        };
        let tick = Duration::from_millis(if i % 7 == 3 { 100 } else { 50 });
        let step = drive.step(allowed, tick, height)?;
        past = past.max(front_along(line, body, step.pose) - gate);
        stood = if step.speed == 0. { stood + 1 } else { 0 };
        if stood > 20 {
            break;
        }
    }
    Ok(past)
}

#[test]
fn it_never_reads_as_past_a_gate_that_holds_it() {
    // The corner of a road that it cuts across, with the gate everywhere.
    for (first, way) in [(13., 1.), (20., 1.), (13., -1.), (20., -1.)] {
        let line = track(&corner_after(first, way));
        for turn in [0., 60., -60.] {
            let from = turned_away(&line, 0., 10. * way, turn);
            let front = front_along(&line, BODY, from);
            for i in 0..200 {
                let gate = front + 0.05 + 0.17 * f64::from(i);
                for run_in in ways(10.) {
                    let past = past_a_closed_gate(&line, BODY, from, run_in, &[gate], 1500);
                    let past = past.unwrap();
                    assert!(past <= 1e-3, "{past} m past, gate {gate}, front {front}");
                }
            }
        }
    }
    let mut dice = Dice(5);
    let mut drives = 0;
    for _ in 0..1500 {
        let line = track(&made_up_road(&mut dice));
        let along = dice.roll(0., line.length() - 70.);
        let far = [11.9, 29.9][drives % 2];
        let left = dice.roll(1., far) * dice.roll(-1., 1.).signum();
        let turn = dice.roll(0., 1.).round() * dice.roll(-95., 95.);
        let from = turned_away(&line, along, left, turn);
        let gates: Vec<_> = (0..4)
            .map(|_| along + dice.roll(-5., 60.))
            .chain([line.length() - 1.])
            .collect();
        for (n, run_in) in ways(left).enumerate() {
            if let Ok(past) = past_a_closed_gate(&line, BODY, from, run_in, &gates, 1500) {
                assert!(past <= 1e-3, "{past} m past, turned {turn}, 1 in {run_in}");
                drives += usize::from(n == 0);
            }
        }
    }
    assert!(drives > 1300, "{drives}");
}

#[test]
fn it_arrives_with_a_stop_kept_at_the_very_end() {
    let mut dice = Dice(9);
    let mut drives = 0;
    for i in 0..600 {
        let line = match i % 2 {
            0 => track(&straight(150.)),
            _ => track(&made_up_road(&mut dice)),
        };
        let left = dice.roll(0., 11.9) * dice.roll(-1., 1.).signum();
        // Joined a few metres before the end, or half a metre beside it there.
        let needs = (5. * left.abs() + dice.roll(-2.6, 3.)).max(0.) + BODY.half_length;
        let from = beside(&line, line.length() - needs, left);
        let Ok(mut drive) = Drive::start(line.clone(), BODY, from) else {
            continue;
        };
        // At the end, or anything up to 9 cm before it.
        let before = [0., 1e-5, 1e-3, 0.03, 0.09][i / 2 % 5];
        let gate = line.length() - before;
        let steps = until_arrival(&mut drive, |_| stop(gate), flat(20.));
        let front = front_along(&line, BODY, steps.last().unwrap().pose);
        // Some begin beside the end, with the front there already.
        let began = front_along(&line, BODY, from);
        if i % 2 == 0 {
            let past = front - gate.max(began);
            assert!(past < 1e-3, "{past} m past");
        }
        let end = line.at(line.length() - BODY.half_length);
        let [x, _, z] = minus(place(steps.last().unwrap().pose), end);
        // 0.35 m short of the end, and what is left of the way over 0.35 m earlier.
        let within = if before == 0. { 0.6 } else { 0.35 + 0.57 };
        assert!(x.hypot(z) < within, "{}", x.hypot(z));
        drives += 1;
    }
    assert!(drives > 400, "{drives}");
}

#[test]
fn it_does_not_turn_while_it_stands_and_then_jump() {
    let mut dice = Dice(3);
    let line = track(&straight(150.));
    let mut turned_in = 0;
    for _ in 0..1500 {
        // From a speed that takes whole ticks to brake from, with the stop at
        // the last point: what is left at the end is nothing but rounding.
        let slow = Allowed {
            top_speed: 0.2 * dice.roll(1., 6.).floor(),
            ..FREE
        };
        let from = standing(200., 20., 101., dice.roll(40., 170.) as f32);
        let mut drive = Drive::start(line.clone(), BODY, from).unwrap();
        for _ in 0..dice.roll(10., 60.) as usize {
            let tick = Duration::from_millis(dice.roll(10., 101.) as u64);
            drive.step(slow, tick, flat(20.)).unwrap();
        }
        let gate = stop(drive.along() + BODY.half_length + drive.stopping_distance());
        let mut last = drive.step(gate, TICK, flat(20.)).unwrap();
        for _ in 0..200 {
            last = drive.step(gate, TICK, flat(20.)).unwrap();
        }
        turned_in += usize::from(attitude(last.pose)[0].abs() < 10.);
        let mut largest = Largest::default();
        let next = drive.step(FREE, TICK, flat(20.)).unwrap();
        largest.turn(last.pose, next.pose, next.speed / 2., 0.05);
        assert!(largest.beyond < 1e-3, "{largest:?}");
    }
    assert!(turned_in < 500, "{turned_in}");
}

#[test]
fn backing_up_obeys_a_vehicle_held_still() {
    let hold = Allowed {
        stop_at: None,
        top_speed: 0.,
    };
    let mut drive = begin(&straight(150.), 0.);
    for _ in 0..60 {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    while drive.speed() > 0. {
        drive.step(hold, TICK, flat(20.)).unwrap();
    }
    let stood = drive.along();
    drive.back_up(6.);
    for _ in 0..40 {
        let step = drive.step(hold, TICK, |_| panic!("asked")).unwrap();
        assert_eq!((step.speed, drive.along()), (0., stood));
    }
    // Held again half way: it brakes, stands, and then does the rest.
    for _ in 0..40 {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    assert_eq!(drive.speed(), WALKING_MPS);
    for _ in 0..8 {
        drive.step(hold, TICK, flat(20.)).unwrap();
    }
    let half_way = drive.along();
    for _ in 0..40 {
        let step = drive.step(hold, TICK, |_| panic!("asked")).unwrap();
        assert_eq!((step.speed, drive.along()), (0., half_way));
    }
    assert!(half_way < stood - 1. && half_way > stood - 5.);
    drive.step(FREE, TICK, flat(20.)).unwrap();
    while drive.speed() > 0. {
        drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    assert!((stood - drive.along() - 6.).abs() < 1e-3);
}

#[test]
fn it_backs_round_a_corner_with_its_nose_on_the_road() {
    let points = corner_after(40., 1.);
    let mut drive = begin(&points, 0.);
    let mut last = drive.step(FREE, TICK, flat(20.)).unwrap();
    while drive.along() < 55. {
        last = drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    drive.back_up(40.);
    while drive.speed() > 0. {
        last = drive.step(FREE, TICK, flat(20.)).unwrap();
    }
    let (from, stood) = (last.pose, drive.along());
    let mut steps = Vec::new();
    while steps.is_empty() || drive.speed() > 0. {
        assert!(steps.len() < 4000);
        let step = drive.step(FREE, TICK, flat(20.)).unwrap();
        // The two points of the road the facing comes from.
        let (back, ahead) = (
            drive.track().at(drive.along() - 2.28),
            drive.track().at(drive.along() + 2.28),
        );
        let road = (ahead[0] - back[0]).atan2(ahead[2] - back[2]).to_degrees();
        let off = turn_between(attitude(step.pose)[0], road);
        assert!(off < 10., "{off} degrees off the road");
        steps.push(step);
    }
    assert!((stood - drive.along() - 40.).abs() < 1e-3);
    Largest::of(from, &steps).assert_smooth();
}

#[test]
fn it_leans_with_ground_that_slopes_both_ways() {
    // Up 25 degrees the way it goes, up 20 degrees to its left.
    let (ahead, left) = (25f64.to_radians().tan(), 20f64.to_radians().tan());
    let ground = |x: f64, z: f64| 20. + (z - 100.) * ahead + (x - 200.) * left;
    let points: Vec<_> = (0..40)
        .map(|i| 100. + 3. * i as f64)
        .map(|z| [200., ground(200., z), z])
        .collect();
    let mut drive = begin(&points, 0.);
    let mut asked = Vec::new();
    let steps = until_arrival(
        &mut drive,
        |_| FREE,
        |p| {
            asked.push(p);
            Some(ground(p[0], p[2]))
        },
    );
    let last = steps.last().unwrap().pose;
    // Its floor is the ground's own plane.
    for (local, name) in [([1., 0., 0.], "left"), ([0., 0., 1.], "nose")] {
        let [x, y, z] = turned(last, local);
        assert!((y - x * left - z * ahead).abs() < 1e-3, "{name}");
    }
    // Each axle is asked about at the road's height where it is, not the middle's.
    for p in asked.iter().skip(200) {
        let road = ground(200., p[2].min(217.));
        assert!((p[1] - road).abs() < 0.01, "{} for {road}", p[1]);
    }
}

/// What one drive over one line came to.
#[derive(Default)]
struct Driven {
    seconds: f64,
    largest: Largest,
    /// The most between the nose and the way the vehicle goes, degrees.
    askew: f64,
    /// The slowest between the first and the last 20 m.
    slowest: f64,
    steepest: f64,
    /// Farthest any front went past a stop that could be held.
    past: f64,
    /// Times the brake went on.
    brakes: usize,
}

/// Drives a line over ground as high as the line itself. With `stops`, one
/// appears every 40 m just where the vehicle can still hold it, for 2 s, and
/// some ticks are slow.
fn drive_line(points: &Arc<[[f64; 3]]>, body: Body, turned_by: f64, stops: bool) -> Driven {
    let line = Arc::new(Track::new(points.clone()).unwrap());
    let (first, second) = (line.at(0.), line.at(2.));
    let facing = (second[0] - first[0])
        .atan2(second[2] - first[2])
        .to_degrees()
        + turned_by;
    let from = standing(first[0], first[1], first[2], facing as f32);
    let mut drive = Drive::start(line.clone(), body, from).unwrap();
    let mut driven = Driven {
        slowest: f64::INFINITY,
        ..Driven::default()
    };
    let (mut before, mut braked, mut next_stop) = (from, false, 40.);
    let (mut held, mut since): (Option<f64>, usize) = (None, 0);
    for i in 0..20_000 {
        if stops && held.is_none() && drive.along() > next_stop {
            held = Some(drive.along() + body.half_length + drive.stopping_distance());
            (next_stop, since) = (drive.along() + 40., i);
        }
        if i >= since + 40 {
            held = None;
        }
        let slow = stops && i % 17 == 0;
        let tick = Duration::from_millis(if slow { 900 } else { 50 });
        let along = drive.along();
        let ground = |p: [f64; 3]| {
            let (near, _) = line.nearest_between(p, [along - 30., along + 30.], LEVEL);
            Some(line.at(near)[1])
        };
        let allowed = Allowed {
            stop_at: held,
            ..FREE
        };
        let step = drive.step(allowed, tick, ground).unwrap();
        if !slow {
            driven.largest.take(before, step.pose);
        }
        if let Some(line) = held {
            driven.past = driven.past.max(drive.along() + body.half_length - line);
        }
        let mut moved = minus(place(step.pose), place(before));
        moved[1] = 0.;
        if size(moved) > 0.05 {
            let mut level = nose(step.pose);
            level[1] = 0.;
            driven.askew = driven.askew.max(degrees_between(level, moved));
        }
        if (20. ..line.length() - 20.).contains(&along) {
            driven.slowest = driven.slowest.min(step.speed);
        }
        driven.steepest = driven.steepest.max(attitude(step.pose)[1].abs());
        driven.brakes += usize::from(step.brake && !braked);
        driven.seconds += tick.as_secs_f64().min(0.1);
        (before, braked) = (step.pose, step.brake);
        if step.arrived {
            return driven;
        }
    }
    panic!("it never arrives");
}

type Corners = [[f64; 2]; 4];

/// The most a corner of one body is from the same one of another.
fn moved(from: &Corners, to: &Corners) -> f64 {
    let corners = from.iter().zip(to);
    let moved = corners.map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
    moved.fold(0., f64::max)
}

/// How far any part of a body is outside all of these.
fn outside(body: &Corners, all: &[&Corners]) -> f64 {
    const PARTS: usize = 8;
    let edges = (0..4).map(|n| [body[n], body[(n + 1) % 4]]);
    let points = edges.flat_map(|[a, b]| {
        (0..PARTS).map(move |n| {
            let part = n as f64 / PARTS as f64;
            [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * part)
        })
    });
    let far = points.map(|point| {
        let gaps = all
            .iter()
            .map(|one| crate::vehicle_contacts::gap(one, point));
        gaps.fold(f64::INFINITY, f64::min)
    });
    far.fold(0., f64::max)
}

/// How well the places looked at on the way over to a line cover it: the most a
/// corner moves between two, how far the last is off the line, and how far any
/// part of the body gets outside all of them when it drives there at full speed,
/// until it is well on the line. From where it joins that on, the places a body
/// has on it count as looked at.
#[derive(Debug, Default)]
struct Covered {
    looks: usize,
    gap: f64,
    ends_off: f64,
    strays: f64,
}

impl Covered {
    /// What is between the soonest and the latest its nose comes round is not
    /// looked at.
    fn is_good(&self, strays: f64) -> bool {
        self.gap <= 1. + 1e-9 && self.ends_off < 0.6 && self.strays <= strays
    }
}

fn covered(
    line: &Arc<Track>,
    body: Body,
    from: Pose,
    run_in: f64,
) -> Result<Covered, &'static str> {
    let mut drive = Drive::start_by(line.clone(), body, from, Some(run_in))?;
    let mut covered = Covered::default();
    let ways = [false, true].map(|late| {
        let way: Option<Vec<_>> = drive.way_over(late, 1.).collect();
        way.expect("it never turns on the spot")
    });
    for places in &ways {
        covered.looks += places.len();
        for pair in places.windows(2) {
            covered.gap = covered.gap.max(moved(&pair[0], &pair[1]));
        }
        let end = places[places.len() - 1];
        let middle = [0, 1].map(|axis| (end[0][axis] + end[2][axis]) / 2.);
        let pieces = line.points.windows(2).map(|ends| {
            let [a, b] = [0, 1].map(|n: usize| [ends[n][0], ends[n][2]]);
            crate::vehicle_contacts::gap(&[a, b, b, a], middle)
        });
        covered.ends_off = covered.ends_off.max(pieces.fold(f64::INFINITY, f64::min));
    }
    const PAST: f64 = 15.;
    let joined = drive.from + drive.off[0].hypot(drive.off[2]) * drive.run_in;
    let on_line = |s: f64| {
        let ([x, _, z], half_length) = (line.at(s), body.half_length);
        let facing = line.facing(s, FACING * half_length);
        CORNERS.map(|(left, front)| {
            let off = level_offset(facing, left * body.half_width, front * half_length);
            [x + off[0], z + off[1]]
        })
    };
    let mut last = [0; 2];
    while drive.now.s < (joined + PAST).min(drive.end() - 1.) {
        let along = drive.along();
        let ground = |p: [f64; 3]| {
            let (near, _) = line.nearest_between(p, [along - 30., along + 30.], LEVEL);
            Some(line.at(near)[1])
        };
        drive.step(FREE, TICK, ground)?;
        let now = drive.body_with(drive.now.s, drive.now.facing);
        let mut near = Vec::new();
        for (places, last) in ways.iter().zip(&mut last) {
            while *last + 1 < places.len()
                && moved(&now, &places[*last + 1]) <= moved(&now, &places[*last])
            {
                *last += 1;
            }
            near.extend(&places[last.saturating_sub(12)..(*last + 13).min(places.len())]);
        }
        let around = (-10..=10).map(|n| drive.now.s + 0.25 * f64::from(n));
        let on_line: Vec<_> = around.filter(|&s| s >= joined).map(on_line).collect();
        near.extend(&on_line);
        covered.strays = covered.strays.max(outside(&now, &near));
    }
    Ok(covered)
}

#[test]
fn the_way_onto_a_made_up_road_is_looked_at_metre_by_metre() {
    let mut dice = Dice(29);
    let (mut looked, mut strays) = (0, 0_f64);
    for i in 0..600 {
        let line = match i % 3 {
            0 => track(&corner_after(
                dice.roll(13., 40.),
                dice.roll(-1., 1.).signum(),
            )),
            _ => track(&made_up_road(&mut dice)),
        };
        let along = dice.roll(0., (line.length() - 70.).max(1.));
        let left = dice.roll(3., 29.9) * dice.roll(-1., 1.).signum();
        let turn = dice.roll(0., 1.).round() * dice.roll(-95., 95.);
        let from = turned_away(&line, along, left, turn);
        for run_in in ways(left) {
            if let Ok(way) = covered(&line, BODY, from, run_in) {
                assert!(
                    way.is_good(0.55),
                    "{i}: {along} {left} {turn} 1 in {run_in} {way:?}"
                );
                strays = strays.max(way.strays);
                looked += 1;
            }
        }
    }
    println!("{looked} ways, {strays:.2} m outside the places looked at");
    assert!(looked > 700, "{looked}");
}

/// It is fast where it joins the line. Where the line bends away there it has to
/// brake before its nose comes round.
#[test]
fn the_way_onto_a_gentle_bend_is_looked_at_until_the_nose_is_round() {
    const RADIUS: f64 = 30.;
    for (straight, left) in [(17, 14.), (27, 20.), (39, 26.)] {
        let (mut at, mut heading) = ([1000., 20., 1000.], 0_f64);
        let mut points = vec![at];
        for metre in 0..straight + 90 {
            if metre >= straight && heading < 50_f64.to_radians() {
                heading += 1. / RADIUS;
            }
            at[0] += heading.sin();
            at[2] += heading.cos();
            points.push(at);
        }
        let line = track(&points);
        for left in [left, -left] {
            let from = turned_away(&line, 5., left, 0.);
            let way = covered(&line, BODY, from, Drive::run_ins(left.abs())[0]).unwrap();
            assert!(way.is_good(0.55), "{straight} {left} {way:?}");
        }
    }
}

/// Starts every 10 m beside every real line, on both sides, with the nose along
/// it, turned towards it by 30, 60 or 90 degrees, or away from it by 60. On a
/// few of these ways, counted with the roads of all maps in one directory, some of
/// the body gets a little more than half a metre outside: no more may.
#[test]
#[ignore = "needs MAG_VEHICLE_ROUTES_DIR: a directory of vehicle route documents"]
fn the_way_onto_every_real_line_is_looked_at_metre_by_metre() {
    let mut dice = Dice(23);
    const FEW: usize = 3;
    let (mut failed, mut over) = (0, 0);
    let turns = [0., 30., 60., 90., -60.];
    let mut found = turns.map(|_| Vec::new());
    for (points, body) in real_lines() {
        let line = Arc::new(Track::new(points).unwrap());
        for i in 0..(line.length() / 10.) as usize {
            for side in [-1., 1.] {
                for [near, far] in [[3., 12.], [12., 20.], [20., 30.]] {
                    let left = side * dice.roll(near, far);
                    for (turn, found) in turns.iter().zip(&mut found) {
                        let from = turned_away(&line, 10. * i as f64, left, -side * turn);
                        for run_in in ways(left) {
                            if let Ok(way) = covered(&line, body, from, run_in) {
                                failed += usize::from(!way.is_good(0.65));
                                over += usize::from(way.strays > 0.5);
                                found.push(way);
                            }
                        }
                    }
                }
            }
        }
    }
    for (turn, found) in turns.iter().zip(&found) {
        let most = |of: fn(&Covered) -> f64| found.iter().map(of).fold(0., f64::max);
        println!(
            "{turn} degrees: {} ways, {} looks at most, {:.2} m apart, the last {:.2} m \
             off the line; {} over 0.5 m outside, {:.2} m at most",
            found.len(),
            most(|way| way.looks as f64),
            most(|way| way.gap),
            most(|way| way.ends_off),
            found.iter().filter(|way| way.strays > 0.5).count(),
            most(|way| way.strays),
        );
        assert!(!found.is_empty());
    }
    assert_eq!(failed, 0);
    assert!(over <= FEW, "{over}");
}

/// Real lines, which stay outside this repository. It prints no places.
#[test]
#[ignore = "needs MAG_VEHICLE_ROUTES_DIR: a directory of vehicle route documents"]
fn it_drives_every_real_line() {
    println!(
        "line length_m seconds average slowest step_m rise_m yaw_dps pitch_dps roll_dps \
         steepest askew brakes | stops: past_m step_m yaw_dps | turned 100: yaw_dps seconds"
    );
    let (mut lines, mut failed) = (0, 0);
    for (number, (points, body)) in real_lines().into_iter().enumerate() {
        let length = Track::new(points.clone()).unwrap().length();
        let free = drive_line(&points, body, 0., false);
        let stopped = drive_line(&points, body, 0., true);
        let turned = drive_line(&points, body, 100., false);
        let average = (length - body.half_length) / free.seconds;
        let l = &free.largest;
        println!(
            "{number} {length:.0} {:.1} {average:.2} {:.2} {:.3} {:.3} {:.1} {:.1} \
             {:.1} {:.1} {:.1} {} | {:.6} {:.3} {:.1} | {:.1} {:.1}",
            free.seconds,
            free.slowest,
            l.metres,
            l.height,
            l.yaw * 20.,
            l.pitch * 20.,
            l.roll * 20.,
            free.steepest,
            free.askew,
            free.brakes,
            stopped.past,
            stopped.largest.metres,
            stopped.largest.yaw * 20.,
            turned.largest.yaw * 20.,
            turned.seconds,
        );
        let smooth = |l: &Largest| l.metres <= 0.5 && l.yaw * 20. <= 60.;
        let good = [&free, &stopped, &turned]
            .iter()
            .all(|driven| smooth(&driven.largest))
            && stopped.past < 1e-6
            && (5. ..=9.).contains(&average);
        lines += 1;
        if !good {
            failed += 1;
            println!("^ FAILED");
        }
    }
    println!("{lines} lines, {failed} failed");
    assert!(lines > 0 && failed == 0);
}

/// Starts beside every real line, up to 30 m off, on both sides, every 25 m.
#[test]
#[ignore = "needs MAG_VEHICLE_ROUTES_DIR: a directory of vehicle route documents"]
fn it_joins_every_real_line_from_the_side() {
    let mut dice = Dice(11);
    let mut refused = std::collections::BTreeMap::<_, (usize, f64)>::new();
    let (mut worst, mut drives, mut failed) = (Joined::default(), 0, 0);
    let (mut gated, mut through, mut to_end) = (0, 0, 0);
    for (points, body) in real_lines() {
        let line = Arc::new(Track::new(points).unwrap());
        for i in 0..(line.length() / 25.) as usize {
            for side in [-1., 1.] {
                let along = 25. * i as f64;
                let left = side * dice.roll(1., 30.);
                let turn = dice.roll(0., 1.).round() * dice.roll(-95., 95.);
                let from = turned_away(&line, along, left, turn);
                let gates: Vec<_> = (0..3).map(|_| along + dice.roll(-5., 60.)).collect();
                for run_in in ways(left) {
                    let past = past_a_closed_gate(&line, body, from, run_in, &gates, 1500);
                    let Ok(past) = past else { continue };
                    gated += usize::from(past > -100.);
                    if past > 1e-3 {
                        through += 1;
                        println!("GATE passed by {past:.2} m, turned {turn:.0}, 1 in {run_in}");
                    }
                }
                // Straight on to an end that the caller keeps as a stop.
                if let Ok(mut drive) = Drive::start(line.clone(), body, from)
                    && line.length() - along < 80.
                {
                    let gate = line.length() - [0., 1e-5, 1e-3, 0.03, 0.09][to_end % 5];
                    until_arrival(&mut drive, |_| stop(gate), |p| Some(p[1]));
                    to_end += 1;
                }
                for run_in in ways(left) {
                    let joined = match join(&line, body, from, run_in, &mut dice) {
                        Ok(joined) => joined,
                        Err(reason) => {
                            let entry = refused.entry(reason).or_default();
                            *entry = (entry.0 + 1, entry.1.max(line.length() - along));
                            continue;
                        }
                    };
                    drives += 1;
                    let l = &joined.largest;
                    let good = joined.past < 1e-3
                        // From far off in a bend the front is nearest to a part of the
                        // road it only comes across.
                        && (joined.ahead.iter().all(|ahead| *ahead <= 2.5) || left.abs() > 12.)
                        // With its nose still off the road at the end it is short.
                        && (joined.short.abs() < 0.6 || turn != 0.)
                        && joined.beside < 0.6
                        && l.metres <= 0.5
                        && l.yaw <= 3.
                        && l.beyond < 1e-3;
                    if !good {
                        failed += 1;
                        println!(
                            "FAILED 1 in {run_in} {along:.0} of {:.0}: {joined:?}",
                            line.length()
                        );
                    }
                    worst.past = worst.past.max(joined.past);
                    for (worst, ahead) in worst.ahead.iter_mut().zip(joined.ahead) {
                        *worst = worst.max(ahead);
                    }
                    worst.behind = worst.behind.max(joined.behind);
                    worst.jump = worst.jump.max(joined.jump);
                    worst.short = worst.short.max(joined.short.abs());
                    worst.beside = worst.beside.max(joined.beside);
                    let w = &mut worst.largest;
                    w.metres = w.metres.max(l.metres);
                    w.height = w.height.max(l.height);
                    w.yaw = w.yaw.max(l.yaw);
                    w.pitch = w.pitch.max(l.pitch);
                    w.roll = w.roll.max(l.roll);
                    w.beyond = w.beyond.max(l.beyond);
                }
            }
        }
    }
    println!("{drives} joined, {failed} failed, worst {worst:?}");
    println!("refused, with the most road left: {refused:?}");
    println!("{gated} met a closed gate, {through} passed it; {to_end} arrived at a stop");
    assert!(drives > 0 && failed == 0 && through == 0);
}

fn real_lines() -> Vec<(Arc<[[f64; 3]]>, Body)> {
    let directory = std::env::var("MAG_VEHICLE_ROUTES_DIR").expect("MAG_VEHICLE_ROUTES_DIR");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .collect();
    files.sort();
    let mut lines = Vec::new();
    for file in files {
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        for route in document["routes"].as_array().unwrap() {
            let points: Vec<[f64; 3]> = serde_json::from_value(route["points"].clone()).unwrap();
            // The study files name no body.
            let half: Option<[f64; 2]> =
                serde_json::from_value(route["half_extents"].clone()).unwrap();
            let [half_width, half_length] = half.unwrap_or([1.8, 3.8]);
            let body = Body {
                half_width,
                half_length,
                ..BODY
            };
            lines.push((points.into(), body));
        }
    }
    lines
}
