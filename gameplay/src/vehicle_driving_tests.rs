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
        for step in steps {
            largest.take(before, step.pose);
            before = step.pose;
        }
        largest
    }
    /// What a client may see within one tick.
    fn assert_smooth(&self) {
        assert!(self.metres <= 0.5, "{self:?}");
        assert!(self.height <= 0.21, "{self:?}");
        assert!(self.yaw <= 3., "{self:?}");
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
    assert!(line - front(&drive) < 0.2, "it stops at the line");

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
        assert!(front > line - 0.11, "{} m short", line - front);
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
    for (x, facing) in [(205., 0.), (188.5, 0.), (195., 60.), (202., -95.)] {
        let from = standing(x, 20.4, 131., facing);
        let mut drive = Drive::start(track(&points), BODY, from).unwrap();
        assert!((drive.along() - 31.).abs() < 1e-6);
        let steps = until_arrival(&mut drive, |_| FREE, flat(20.));
        Largest::of(from, &steps).assert_smooth();
        // One metre sideways for five along, then on the line for good.
        let mut before = place(from);
        for step in &steps {
            let now = place(step.pose);
            let (side, on) = (now[0] - before[0], now[2] - before[2]);
            assert!(side.abs() <= on / 5. + 1e-4, "{side} for {on}");
            assert!(side.hypot(on) <= 0.45 + 1e-4, "faster than cruise");
            // It started 0.4 m up, and comes down as gently.
            let down = before[1] - now[1];
            assert!((-1e-4..=on / 5. + 1e-4).contains(&down), "{down} for {on}");
            assert!((now[0] - 200.).abs() <= (before[0] - 200.).abs() + 1e-4);
            before = now;
        }
        let run_in = 5. * (x - 200.).abs();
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
    assert_eq!(refused(212.5, 20., 131., 0.), "vehicle_too_far_from_route");
    assert_eq!(refused(200., 20., 80., 0.), "vehicle_too_far_from_route");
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
        steps.push(drive.step(stop(46.), TICK, ground).unwrap());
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
    let held = drive.step(stop(46.), TICK, |_| panic!("asked")).unwrap();
    assert_eq!(held.pose, last);
}

#[test]
fn the_outline_is_the_body_on_its_way() {
    let body_of = |pose: Pose| {
        [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(left, front)| {
            let offset = turned(pose, [left * BODY.half_width, 0., front * BODY.half_length]);
            [
                f64::from(pose.position.x) + offset[0],
                f64::from(pose.position.z) + offset[2],
            ]
        })
    };
    let close = |a: [[f64; 2]; 4], b: [[f64; 2]; 4], within: f64| {
        for (a, b) in a.iter().zip(b) {
            let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!(apart < within, "{a:?} {b:?}");
        }
    };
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
        close(drive.outline(s), foreseen, 0.05);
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
        let (back, ahead) = (line.at(along - 2.), line.at(along + 2.));
        let way = [ahead[0] - back[0], 0., ahead[2] - back[2]];
        let here = line.at(along);
        let ground = |p: [f64; 3]| {
            let front = dot(minus(p, here), way) / size(way);
            Some(line.at(along + front)[1])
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

/// Real lines, which stay outside this repository. It prints no places.
#[test]
#[ignore = "needs MAG_VEHICLE_ROUTES_DIR: a directory of vehicle route documents"]
fn it_drives_every_real_line() {
    let directory = std::env::var("MAG_VEHICLE_ROUTES_DIR").expect("MAG_VEHICLE_ROUTES_DIR");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .collect();
    files.sort();
    println!(
        "file line length_m seconds average slowest step_m rise_m yaw_dps pitch_dps roll_dps \
         steepest askew brakes | stops: past_m step_m yaw_dps | turned 100: yaw_dps seconds"
    );
    let (mut lines, mut failed) = (0, 0);
    for (number, file) in files.iter().enumerate() {
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        for (index, route) in document["routes"].as_array().unwrap().iter().enumerate() {
            let points: Vec<[f64; 3]> = serde_json::from_value(route["points"].clone()).unwrap();
            let points: Arc<[[f64; 3]]> = points.into();
            // The study files name no body.
            let half: Option<[f64; 2]> =
                serde_json::from_value(route["half_extents"].clone()).unwrap();
            let [half_width, half_length] = half.unwrap_or([1.8, 3.8]);
            let body = Body {
                half_width,
                half_length,
                ..BODY
            };
            let length = Track::new(points.clone()).unwrap().length();
            let free = drive_line(&points, body, 0., false);
            let stopped = drive_line(&points, body, 0., true);
            let turned = drive_line(&points, body, 100., false);
            let average = (length - half_length) / free.seconds;
            let l = &free.largest;
            println!(
                "{number} {index} {length:.0} {:.1} {average:.2} {:.2} {:.3} {:.3} {:.1} {:.1} \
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
    }
    println!("{lines} lines, {failed} failed");
    assert!(lines > 0 && failed == 0);
}
