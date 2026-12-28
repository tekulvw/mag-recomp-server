use super::*;

const NOW: Duration = Duration::from_secs(1000);

fn after(seconds: f64) -> Duration {
    NOW + Duration::from_secs_f64(seconds)
}
fn job(vehicle: u16, obstacles: &[u16]) -> Job {
    Job {
        vehicle,
        team: 0,
        obstacles: obstacles.to_vec(),
        since: NOW,
    }
}
fn helper(squad: u16, distance_m: f64) -> Helper {
    Helper {
        squad,
        team: 0,
        human_order: false,
        distance_m,
    }
}
fn led(squad: u16, distance_m: f64) -> Helper {
    Helper {
        human_order: true,
        ..helper(squad, distance_m)
    }
}
/// The squads of a job, in the order they joined.
fn squads(jobs: &Jobs, vehicle: u16) -> Vec<u16> {
    let mut squads: Vec<_> = jobs
        .held
        .iter()
        .filter(|(_, h)| h.vehicle == vehicle)
        .collect();
    squads.sort_by_key(|(_, h)| h.joined);
    squads.into_iter().map(|(s, _)| *s).collect()
}
fn events(jobs: &mut Jobs) -> Vec<String> {
    jobs.changes
        .drain(..)
        .map(|c| c.record(NOW)["event"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn one_squad_at_once_and_a_second_after_ninety_seconds() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30, 32]));
    let all = [
        helper(0, 50.),
        helper(1, 40.),
        helper(2, 60.),
        helper(3, 70.),
    ];
    jobs.assign(&all, |_| true, NOW);
    assert_eq!(squads(&jobs, 4), [1], "the nearest");
    assert_eq!(events(&mut jobs), ["opened", "assigned"]);
    jobs.assign(&all, |_| true, after(89.9));
    assert_eq!(squads(&jobs, 4), [1]);
    jobs.assign(&all, |_| true, after(90.));
    assert_eq!(squads(&jobs, 4), [1, 0]);
    assert_eq!(events(&mut jobs), ["second_squad"]);
    // Never a third.
    jobs.assign(&all, |_| true, after(1200.));
    assert_eq!(squads(&jobs, 4), [1, 0]);
    assert!(events(&mut jobs).is_empty(), "nothing said twice");
}

#[test]
fn squads_of_the_other_team_never_help() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    let other = Helper {
        team: 1,
        ..helper(16, 1.)
    };
    jobs.assign(&[other], |_| true, NOW);
    assert!(squads(&jobs, 4).is_empty());
    assert_eq!(jobs.waited(4, after(5.)), Some(Duration::from_secs(5)));
    jobs.assign(&[other, helper(0, 900.)], |_| true, after(6.));
    assert_eq!(squads(&jobs, 4), [0]);
}

#[test]
fn a_players_squad_comes_last_and_is_let_go_when_another_is_free() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.assign(&[led(0, 5.), helper(1, 500.)], |_| true, NOW);
    assert_eq!(squads(&jobs, 4), [1]);
    // A player takes the squad's lead and nobody else is there: it goes on.
    jobs.assign(&[led(1, 5.)], |_| true, after(10.));
    assert_eq!(squads(&jobs, 4), [1]);
    // Another squad can do it now.
    jobs.assign(&[led(1, 5.), helper(2, 500.)], |_| true, after(11.));
    assert_eq!(squads(&jobs, 4), [2]);
    assert_eq!(
        events(&mut jobs),
        ["opened", "assigned", "released", "assigned"]
    );
}

#[test]
fn the_first_standing_obstacle_of_the_road_is_worked_again_after_a_repair() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[32, 30]));
    let all = [helper(0, 1.)];
    assert_eq!(jobs.work_of(0), None);
    jobs.assign(&all, |_| true, NOW);
    assert_eq!(jobs.work_of(0), Some(32), "as listed, not by index");
    assert_eq!(jobs.work_of(1), None);
    jobs.assign(&all, |o| o != 32, after(60.));
    assert_eq!(jobs.work_of(0), Some(30));
    // The defenders repair the one behind them.
    jobs.assign(&all, |_| true, after(70.));
    assert_eq!(jobs.work_of(0), Some(32));
    assert_eq!(
        events(&mut jobs),
        ["opened", "assigned", "broken", "repaired"]
    );
}

#[test]
fn an_open_road_frees_its_squads_until_something_on_it_is_repaired() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30, 32]));
    let all = [helper(0, 1.), helper(1, 2.), helper(2, 3.), helper(3, 4.)];
    jobs.assign(&all, |_| true, NOW);
    jobs.assign(&all, |_| false, after(80.));
    assert_eq!(jobs.work_of(0), None);
    assert!(squads(&jobs, 4).is_empty());
    assert_eq!(jobs.waited(4, after(81.)), None, "nothing to wait for");
    events(&mut jobs);
    // Repaired while the squad walks away: the nearest is sent at once, and
    // the second one 90 s later, not at once.
    jobs.assign(&all, |o| o == 30, after(200.));
    assert_eq!(jobs.work_of(0), Some(30));
    assert_eq!(squads(&jobs, 4), [0]);
    assert_eq!(jobs.waited(4, after(210.)), Some(Duration::from_secs(10)));
    assert_eq!(events(&mut jobs), ["repaired", "assigned"]);
    jobs.assign(&all, |o| o == 30, after(290.));
    assert_eq!(squads(&jobs, 4), [0, 1]);
}

#[test]
fn a_job_has_no_end_of_its_own() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    for second in 0..=1200 {
        jobs.assign(&[helper(0, 1.)], |_| true, after(f64::from(second)));
    }
    assert_eq!(jobs.work_of(0), Some(30));
    assert_eq!(
        jobs.waited(4, after(1200.)),
        Some(Duration::from_secs(1200))
    );
}

/// `n` squads, the lowest index nearest.
fn free(n: u16) -> Vec<Helper> {
    (0..n).map(|s| helper(s, f64::from(s) + 1.)).collect()
}
/// Which squads work which obstacle.
fn at_work(jobs: &Jobs) -> Vec<(u16, u16)> {
    (0..16)
        .filter_map(|s| Some((s, jobs.work_of(s)?)))
        .collect()
}
fn younger(seconds: f64, job: Job) -> Job {
    Job {
        since: after(seconds),
        ..job
    }
}

#[test]
fn the_list_is_worked_in_exactly_its_order() {
    let mut jobs = Jobs::default();
    let listed = [32, 7, 40, 30];
    jobs.set(job(4, &listed));
    for (fallen, obstacle) in listed.iter().enumerate() {
        jobs.assign(&free(2), |o| !listed[..fallen].contains(&o), NOW);
        assert_eq!(jobs.work_of(0), Some(*obstacle));
    }
}

#[test]
fn vehicles_behind_one_obstacle_share_its_two_squads() {
    let mut jobs = Jobs::default();
    for (vehicle, obstacles) in [(4, [30, 32]), (5, [30, 34]), (6, [30, 36])] {
        jobs.set(younger(f64::from(vehicle), job(vehicle, &obstacles)));
    }
    jobs.assign(&free(12), |_| true, after(6.));
    assert_eq!(at_work(&jobs), [(0, 30)]);
    jobs.assign(&free(12), |_| true, after(1000.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 30)]);
    // It falls: the two part, and the third road gets its own.
    jobs.assign(&free(12), |o| o != 30, after(1001.));
    let mut works: Vec<u16> = at_work(&jobs).iter().map(|w| w.1).collect();
    works.sort_unstable();
    assert_eq!(works, [32, 32, 34, 34, 36, 36]);
    assert_eq!(jobs.work_of(0), Some(32));
    assert_eq!(jobs.work_of(1), Some(34));
    // It stands again: two of them go back, the others are let go.
    jobs.assign(&free(12), |_| true, after(1002.));
    assert_eq!(at_work(&jobs).len(), 2);
    assert!(at_work(&jobs).iter().all(|w| w.1 == 30));
}

#[test]
fn a_squad_stays_at_the_obstacle_when_only_one_of_its_vehicles_is_gone() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.set(younger(1., job(5, &[30, 34])));
    jobs.assign(&[helper(0, 1.), helper(1, 9.)], |_| true, after(1.));
    jobs.clear(4);
    // Another one is nearer by now.
    jobs.assign(&[helper(0, 9.), helper(1, 1.)], |_| true, after(2.));
    assert_eq!(at_work(&jobs), [(0, 30)]);
}

#[test]
fn a_squad_goes_on_for_the_next_vehicle_when_the_last_job_is_handed_over() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.assign(&[helper(0, 1.), helper(1, 9.)], |_| true, NOW);
    // To another vehicle, or to the same one again.
    for vehicle in [5, 4] {
        let mut jobs = jobs.clone();
        jobs.clear(4);
        assert_eq!(at_work(&jobs), [], "no road, no work");
        jobs.set(younger(1., job(vehicle, &[30, 34])));
        // Another squad is nearer by now.
        jobs.assign(&[helper(0, 9.), helper(1, 1.)], |_| true, after(1.));
        assert_eq!(at_work(&jobs), [(0, 30)], "vehicle {vehicle}");
        assert!(events(&mut jobs).iter().all(|e| e != "released"));
    }
    // Not to the other team's.
    jobs.clear(4);
    jobs.set(Job {
        team: 1,
        ..job(4, &[30])
    });
    let theirs = Helper {
        team: 1,
        ..helper(16, 5.)
    };
    let squads = [helper(0, 1.), helper(1, 9.), theirs];
    jobs.assign(&squads, |_| true, after(1.));
    assert_eq!(at_work(&jobs), []);
    assert_eq!(jobs.work_of(16), Some(30));
    assert!(jobs.works(1, 30) && !jobs.works(0, 30));
}

#[test]
fn all_jobs_together_take_at_most_half_of_the_squads() {
    let mut jobs = Jobs::default();
    for vehicle in 4..8 {
        jobs.set(younger(f64::from(vehicle), job(vehicle, &[26 + vehicle])));
    }
    // Long enough for second squads, but the first ones come before them,
    // and the older jobs before the younger ones.
    for (squads, working) in [(1, 1), (2, 1), (3, 1), (5, 2), (8, 4), (9, 4), (12, 6)] {
        let mut jobs = jobs.clone();
        jobs.assign(&free(squads), |_| true, after(500.));
        let mut obstacles: Vec<u16> = at_work(&jobs).iter().map(|w| w.1).collect();
        obstacles.sort_unstable();
        let expected: Vec<u16> = match working {
            6 => vec![30, 30, 31, 31, 32, 33],
            n => (30..30 + n).collect(),
        };
        assert_eq!(obstacles, expected, "of {squads} squads");
    }
    // Squads are lost: the second ones go first.
    let mut both = jobs.clone();
    both.assign(&free(12), |_| true, after(500.));
    both.assign(&free(8), |_| true, after(501.));
    assert_eq!(at_work(&both), [(0, 30), (1, 31), (2, 32), (3, 33)]);
    // Then those of the younger jobs.
    jobs.assign(&free(8), |_| true, after(8.));
    jobs.assign(&free(4), |_| true, after(9.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 31)]);
    // A job that waits gets the squad of the first road that opens.
    jobs.assign(&free(4), |o| o != 30, after(10.));
    assert_eq!(at_work(&jobs), [(0, 32), (1, 31)]);
}

#[test]
fn a_new_job_gets_an_older_ones_second_squad_rather_than_none() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.assign(&free(4), |_| true, after(100.));
    jobs.assign(&free(4), |_| true, after(190.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 30)]);
    jobs.set(younger(200., job(5, &[34])));
    jobs.assign(&free(4), |_| true, after(200.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 34)]);
    // It stays that way, however long both take.
    jobs.assign(&free(4), |_| true, after(1300.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 34)]);
}

#[test]
fn every_job_gets_its_first_squad_before_any_gets_a_second() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.set(younger(200., job(5, &[34])));
    jobs.assign(&free(6), |_| true, after(200.));
    assert_eq!(at_work(&jobs), [(0, 30), (1, 34), (2, 30)]);
}

#[test]
fn an_empty_list_is_no_job() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[]));
    jobs.set(job(4, &[]));
    assert!(jobs.is_idle(), "nothing to say about it");
    jobs.set(job(4, &[30]));
    jobs.assign(&free(1), |_| true, NOW);
    jobs.set(job(4, &[]));
    jobs.set(job(4, &[]));
    assert_eq!(at_work(&jobs), []);
    assert_eq!(events(&mut jobs), ["opened", "assigned", "cleared"]);
}

#[test]
fn a_job_set_again_keeps_its_age_and_squads_while_an_obstacle_is_the_same() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30, 32]));
    jobs.assign(&[helper(0, 1.)], |_| true, NOW);
    events(&mut jobs);
    // Every tick the same, or only what still stands.
    for (second, obstacles) in [(10., vec![30, 32]), (20., vec![32])] {
        jobs.set(Job {
            since: after(second),
            ..job(4, &obstacles)
        });
    }
    assert_eq!(jobs.waited(4, after(20.)), Some(Duration::from_secs(20)));
    assert_eq!(jobs.work_of(0), Some(32));
    assert!(events(&mut jobs).is_empty());
    // Another road: its own time, but the squad it has stays.
    jobs.set(Job {
        since: after(30.),
        ..job(4, &[37])
    });
    assert_eq!(jobs.waited(4, after(30.)), Some(Duration::ZERO));
    assert_eq!(jobs.work_of(0), Some(37));
    assert_eq!(events(&mut jobs), ["opened"]);
    // The same index for the other team is another job.
    jobs.set(Job {
        team: 1,
        since: after(40.),
        ..job(4, &[37])
    });
    assert_eq!(jobs.work_of(0), None);
}

#[test]
fn a_cleared_job_leaves_nothing_behind() {
    let mut jobs = Jobs::default();
    jobs.set(job(4, &[30]));
    jobs.assign(&[helper(0, 1.)], |_| true, NOW);
    jobs.clear(4);
    jobs.clear(4);
    assert_eq!(jobs.work_of(0), None);
    assert_eq!(jobs.waited(4, NOW), None);
    assert_eq!(events(&mut jobs), ["opened", "assigned", "cleared"]);
    assert!(jobs.is_idle());
}

// ---- Engine checks -------------------------------------------------------

use crate::bot_armed_objectives::tests::{PLANTED, engine, plan_tick, records};

const LANE: u16 = 11;
const ESCORT: u16 = 4;
/// PLANTED stands at (60, 60); squad 0 is nearer to it than squad 1.
const SLOTS: [(u8, u16, f32, f32); 8] = [
    (0, 0, 54., 60.),
    (0, 0, 52., 60.),
    (0, 1, 20., 60.),
    (0, 1, 22., 60.),
    (1, 16, 100., 60.),
    (1, 16, 102., 60.),
    (1, 17, 90., 90.),
    (1, 17, 92., 90.),
];

fn on_road() -> Engine<Vec<u8>> {
    on_road_with(&SLOTS)
}
fn on_road_with(slots: &[(u8, u16, f32, f32)]) -> Engine<Vec<u8>> {
    let mut engine = engine(slots, true);
    engine.bot_registry.director.breach.jobs.set(Job {
        since: Duration::from_millis(100),
        ..job(ESCORT, &[PLANTED])
    });
    engine
}
fn objective(engine: &Engine<Vec<u8>>, squad: u16) -> Option<u16> {
    engine.bot_squad_current_objective(squad)
}
fn told(engine: &Engine<Vec<u8>>) -> Vec<Value> {
    records(engine, "bot_road_breach")
}

#[test]
fn a_job_handed_over_between_two_ticks_keeps_its_squad() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    let of = |e: &Engine<Vec<u8>>| e.bot_registry.director.breach.jobs.work_of(0);
    assert_eq!(of(&e), Some(PLANTED));
    let jobs = &mut e.bot_registry.director.breach.jobs;
    jobs.clear(ESCORT);
    jobs.set(job(ESCORT + 1, &[PLANTED]));
    plan_tick(&mut e, 150);
    assert_eq!(of(&e), Some(PLANTED));
    // Without a next one, the squad is free from the next tick on.
    let jobs = &mut e.bot_registry.director.breach.jobs;
    jobs.clear(ESCORT + 1);
    plan_tick(&mut e, 200);
    assert!(e.bot_registry.director.breach.jobs.held.is_empty());
}

#[test]
fn the_nearest_squad_breaks_the_road_and_one_of_its_bots_goes_to_plant() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    assert_eq!(objective(&e, 0), Some(PLANTED));
    assert_eq!(objective(&e, 1), Some(LANE));
    assert_eq!(objective(&e, 16), Some(LANE), "the other side");
    let planters = e.bot_registry.bots.values().filter(|b| b.task.operator);
    assert_eq!(
        planters
            .filter(|b| b.task.objective == Some(PLANTED))
            .count(),
        1
    );
    assert_eq!(
        e.bot_registry.director.breach.attacked(),
        [PLANTED].into(),
        "demolition teams leave it"
    );
    let told = told(&e);
    assert_eq!(told[0]["event"], "opened");
    assert_eq!(told[0]["obstacles"], json!([PLANTED]));
    assert_eq!(told[1]["event"], "assigned");
    assert_eq!(told[1]["squad_index"], 0);
    assert_eq!(told[1]["objective"], PLANTED);
    assert_eq!(told[1]["vehicle_index"], ESCORT);
    assert_eq!(told.len(), 2);
}

#[test]
fn a_squad_whose_own_lane_is_done_still_does_its_job() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    assert_eq!(e.bot_squad_lane(0), Some(PLANTED));
    e.objective_catalog = None;
    assert_eq!(e.bot_mode_lane(0), None);
    assert_eq!(e.bot_squad_lane(0), Some(PLANTED));
    assert_eq!(e.bot_squad_lane(1), None);
}

#[test]
fn a_squad_with_a_players_order_is_left_to_it() {
    let mut e = on_road();
    let order = |e: &mut Engine<Vec<u8>>| {
        e.bot_registry.director.squad_orders.ordered.insert(0);
    };
    order(&mut e);
    e.refresh_road_jobs(Duration::from_millis(100), 1).unwrap();
    assert_eq!(e.bot_registry.director.breach.jobs.work_of(0), None);
    assert_eq!(
        e.bot_registry.director.breach.jobs.work_of(1),
        Some(PLANTED)
    );
    // An order given to a squad that has a job already.
    let mut e = on_road();
    e.refresh_road_jobs(Duration::from_millis(100), 1).unwrap();
    assert_eq!(
        e.bot_registry.director.breach.jobs.work_of(0),
        Some(PLANTED)
    );
    order(&mut e);
    e.refresh_road_jobs(Duration::from_millis(150), 1).unwrap();
    assert_eq!(e.bot_registry.director.breach.jobs.work_of(0), None);
    assert_eq!(
        e.bot_registry.director.breach.jobs.work_of(1),
        Some(PLANTED)
    );
}

#[test]
fn an_emptied_squad_is_replaced() {
    let mut e = on_road();
    e.refresh_road_jobs(Duration::from_millis(100), 1).unwrap();
    e.bot_registry
        .bots
        .retain(|_, b| b.target.squad.squad_index() != 0);
    e.refresh_road_jobs(Duration::from_millis(150), 1).unwrap();
    assert_eq!(e.bot_registry.director.breach.jobs.work_of(0), None);
    assert_eq!(
        e.bot_registry.director.breach.jobs.work_of(1),
        Some(PLANTED)
    );
}

#[test]
fn the_match_result_and_a_new_world_end_every_job() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    e.match_started = false;
    plan_tick(&mut e, 150);
    assert!(e.bot_registry.director.breach.jobs.is_idle());
    assert_eq!(objective(&e, 0), Some(LANE));
    let last = told(&e).pop().unwrap();
    assert_eq!(
        (&last["event"], &last["reason"]),
        (&json!("cleared"), &json!("match_over"))
    );
    // Nothing more is said about it.
    let n = told(&e).len();
    plan_tick(&mut e, 200);
    assert_eq!(told(&e).len(), n);

    let mut e = on_road();
    plan_tick(&mut e, 100);
    e.clear_bot_world();
    assert!(e.bot_registry.director.breach.jobs.is_idle());
}

#[test]
fn a_delivered_or_destroyed_escort_ends_its_job() {
    use crate::spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::delivery;
    for (delivered, reason) in [(true, "delivered"), (false, "destroyed")] {
        let mut e = delivery::delivery_fixture();
        e.match_started = true;
        e.bot_registry.director.breach.jobs.set(job(ESCORT, &[100]));
        e.refresh_road_jobs(NOW, 1).unwrap();
        assert!(!e.bot_registry.director.breach.jobs.roads.is_empty());
        let ground = e.ground_runtime.as_mut().unwrap();
        let key = ground.get(ESCORT).unwrap().key;
        if delivered {
            ground.deliver(key).unwrap();
        } else {
            ground.apply_lethal(key, u32::MAX, false).unwrap();
        }
        e.refresh_road_jobs(after(1.), 1).unwrap();
        assert!(e.bot_registry.director.breach.jobs.is_idle());
        assert_eq!(told(&e).pop().unwrap()["reason"], reason);
    }
}

#[test]
fn a_job_is_not_changed_when_its_record_fails() {
    let mut e = on_road();
    e.max_log = e.written;
    assert!(e.refresh_road_jobs(NOW, 1).is_err());
    let jobs = &e.bot_registry.director.breach.jobs;
    assert_eq!(jobs.changes.len(), 1, "said again next time");
}

#[test]
fn without_a_job_nothing_is_done_or_told() {
    let mut e = on_road();
    e.bot_registry.director.breach.jobs = Jobs::default();
    let (written, log) = (e.written, e.writer.clone());
    for ms in 0..100 {
        e.refresh_road_jobs(Duration::from_millis(ms), 1).unwrap();
    }
    assert_eq!((e.written, e.writer), (written, log));
}

#[test]
fn a_second_squad_joins_after_ninety_seconds_and_a_repair_calls_them_back() {
    let mut slots = SLOTS;
    (slots[1], slots[3]) = ((0, 2, 12., 60.), (0, 3, 10., 60.));
    let mut e = on_road_with(&slots);
    let tick = |e: &mut Engine<Vec<u8>>, ms: u64| {
        e.refresh_road_jobs(Duration::from_millis(ms), 1).unwrap();
        let jobs = &e.bot_registry.director.breach.jobs;
        [jobs.work_of(0), jobs.work_of(1)]
    };
    assert_eq!(tick(&mut e, 100), [Some(PLANTED), None]);
    assert_eq!(tick(&mut e, 90_099), [Some(PLANTED), None]);
    assert_eq!(tick(&mut e, 90_100), [Some(PLANTED); 2]);
    let waited = |e: &Engine<Vec<u8>>, ms| {
        let jobs = &e.bot_registry.director.breach.jobs;
        jobs.waited(ESCORT, Duration::from_millis(ms))
    };
    assert_eq!(waited(&e, 90_100), Some(Duration::from_secs(90)));
    let world = e.objective_world.clone();
    // The charge goes off: the live state is what counts.
    let objects = e.objective_world.as_mut().unwrap();
    objects
        .development_arm(PLANTED, Duration::from_millis(91_000))
        .unwrap();
    objects.tick(Duration::from_millis(122_000), &Default::default());
    assert!(!crate::bot_breach::standing(objects.state(PLANTED)));
    assert_eq!(tick(&mut e, 122_000), [None; 2]);
    assert_eq!(waited(&e, 122_000), None);
    // It stands again.
    e.objective_world = world;
    assert_eq!(tick(&mut e, 200_000), [Some(PLANTED), None]);
    let said: Vec<_> = told(&e).iter().map(|r| r["event"].clone()).collect();
    let expected = [
        "opened",
        "assigned",
        "second_squad",
        "broken",
        "repaired",
        "assigned",
    ];
    assert_eq!(said, expected);
}

/// The bot that is to plant, and the way to lift it off the ground.
fn planter(e: &Engine<Vec<u8>>) -> Option<u16> {
    let mut all = e.bot_registry.bots.iter();
    all.find(|(_, b)| b.task.operator && b.task.objective == Some(PLANTED))
        .map(|(id, _)| *id)
}
fn grounded(e: &mut Engine<Vec<u8>>, id: u16, grounded: bool) {
    let target = &mut e.bot_registry.bots.get_mut(&id).unwrap().target;
    let runtime = target.runtime.as_mut().unwrap();
    runtime.physics_motion.as_mut().unwrap().grounded = grounded;
}

#[test]
fn a_planter_on_a_road_keeps_the_job_through_a_short_hop() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    let id = planter(&e).unwrap();
    plan_tick(&mut e, 1000);
    grounded(&mut e, id, false);
    for ms in [1050, 1300, 2050] {
        plan_tick(&mut e, ms);
        assert_eq!(planter(&e), Some(id), "at {ms}");
    }
    // Longer than a second is a fall: somebody else goes.
    plan_tick(&mut e, 2100);
    assert!(planter(&e).is_some_and(|other| other != id));

    // Each hop has its own second.
    let mut e = on_road();
    plan_tick(&mut e, 100);
    for (ms, on_ground) in [
        (200, false),
        (1100, false),
        (1150, true),
        (1200, false),
        (2150, false),
    ] {
        grounded(&mut e, id, on_ground);
        plan_tick(&mut e, ms);
        assert_eq!(planter(&e), Some(id), "at {ms}");
    }
}

#[test]
fn a_drop_and_a_planter_without_a_road_are_handed_over_as_before() {
    let mut e = on_road();
    plan_tick(&mut e, 100);
    let id = planter(&e).unwrap();
    grounded(&mut e, id, false);
    e.bot_registry.bots.get_mut(&id).unwrap().drop_committed = true;
    plan_tick(&mut e, 150);
    assert_ne!(planter(&e), Some(id), "a drop");

    // The lane's own planter.
    let mut e = on_road();
    e.bot_registry.director.breach.jobs = Jobs::default();
    plan_tick(&mut e, 100);
    let on_lane = |e: &Engine<Vec<u8>>| {
        let mut all = e.bot_registry.bots.iter();
        all.find(|(_, b)| b.task.operator && b.task.objective == Some(LANE))
            .map(|(id, _)| *id)
    };
    let id = on_lane(&e).unwrap();
    grounded(&mut e, id, false);
    plan_tick(&mut e, 150);
    assert_ne!(on_lane(&e), Some(id));
}

/// Where two tiles of the synthetic navmesh meet, so that the gate parts whole
/// polygons.
const GATE_X: f64 = 50.2;
/// A closed gate across the whole floor, between the attackers at
/// x = 20 and PLANTED.
fn behind_a_gate(with_job: bool) -> Engine<Vec<u8>> {
    let slots = [
        (0, 0, 20., 60.),
        (0, 0, 22., 60.),
        (0, 0, 24., 60.),
        (0, 1, 10., 10.),
        (0, 1, 12., 10.),
        (1, 16, 100., 60.),
        (1, 16, 102., 60.),
        (1, 17, 90., 90.),
        (1, 17, 92., 90.),
        (1, 17, 94., 90.),
    ];
    let mut e = on_road_with(&slots);
    // The clock of the machine is to decide nothing: a search for a way that is
    // shut takes a slow one longer than the planner has in a tick.
    let config = e.bot_registry.config.as_mut().unwrap();
    let policy = config.objective_policy.as_mut().unwrap();
    policy.planning_slice_us = u64::MAX;
    policy.wave_planning_slice_us = u64::MAX;
    if !with_job {
        // Its lane's objective is beyond the gate as well.
        e.bot_registry.director.breach.jobs = Jobs::default();
    }
    e = e.with_fall_damage_rules(fall_damage::Rules {
        schema_version: 1,
        source_build: "synthetic".into(),
        application_id: 20231,
        min_height: 10.,
        damage_factor: 1.,
        minimum_damage_exclusive: 0.,
        jump_fall_state: 0,
        damage_type: 5,
        damage_source_type: 1,
    });
    let (lo, hi) = ([-0.2, 0., -1.], [0.2, 3., 121.]);
    let corner = |k: usize| -> [f64; 3] {
        std::array::from_fn(|axis| {
            if k >> axis & 1 == 0 {
                lo[axis]
            } else {
                hi[axis]
            }
        })
    };
    let sides = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    let triangles: Vec<[usize; 3]> = sides
        .iter()
        .flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]])
        .collect();
    let gate = collision::CollisionWorld::from_bytes(
        &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
            "coordinate_space":"world","metadata":{"map_name":"synthetic","build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[]},
            "instances":[{"id":"gate","vertices_xyz":(0..8).map(corner).collect::<Vec<_>>(),
                "triangles":triangles}]}))
        .unwrap(),
        Default::default(),
    )
    .unwrap();
    let standing = std::sync::Arc::new(
        crate::bot_structure_collision::StructureObstacles::from_surfaces(
            (1, 1),
            vec![(
                "gate".into(),
                crate::dynamic_collision::Pose::at([GATE_X, 0., 0.]),
                gate,
            )],
        ),
    );
    let mesh = e.navmesh_world.clone().unwrap();
    crate::navmesh_structure_gates::install_now(&mesh, Some(&standing)).unwrap();
    e
}
/// Where the squad's bots without the job of planting are sent.
fn supporters(e: &Engine<Vec<u8>>) -> Vec<Option<[f32; 2]>> {
    let bots = e.bot_registry.bots.values();
    bots.filter(|b| b.target.squad.squad_index() == 0 && !b.task.operator)
        .map(|b| b.task.goal.map(|g| [g.x, g.z]))
        .collect()
}
/// Which supporters looked for a way in vain, and when.
fn failed_searches(e: &Engine<Vec<u8>>) -> Vec<(u64, u64)> {
    records(e, "bot_objective_waiting")
        .iter()
        .filter(|r| r["squad_index"] == 0 && r["destination_role"] != "operator")
        .map(when)
        .collect()
}
fn when(record: &serde_json::Value) -> (u64, u64) {
    let number = |key: &str| record[key].as_u64().unwrap();
    (number("object_index"), number("timestamp_ms"))
}

#[test]
fn supporters_wait_before_a_standing_gate_and_go_on_once_it_is_open() {
    let mut e = behind_a_gate(true);
    for ms in (100..2000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let sent = supporters(&e);
    assert_eq!(sent.len(), 2);
    let at: Vec<[f32; 2]> = sent.iter().map(|g| g.expect("sent at once")).collect();
    assert!(at.iter().all(|g| (40. ..50.).contains(&g[0])), "{at:?}");
    let apart = (at[0][0] - at[1][0]).hypot(at[0][1] - at[1][1]);
    assert!(apart >= 1.9, "not on one spot: {at:?}");
    let waits = records(&e, "bot_breach_wait");
    assert_eq!(waits.len(), 2);
    // Looking twice was no second attempt: they keep their first places.
    let tasks = records(&e, "bot_objective_task");
    let mut own = tasks.iter().filter(|r| r["squad_index"] == 0);
    assert!(own.all(|r| r["attempt"] == 0), "{tasks:?}");
    // One tick finds the way shut, the bot's next turn where it ends. That comes
    // after the first pause; then one bot a tick has its way looked for.
    let failed = failed_searches(&e);
    assert_eq!(failed.len(), 2, "no trying again");
    let policy = e.bot_registry.config.as_ref().unwrap();
    let pause = policy.objective_policy.as_ref().unwrap().retry_ms[0];
    let turn = pause..=pause + 50 * e.bot_registry.bots.len() as u64;
    for (bot, ms) in waits.iter().map(when) {
        let mut own = failed.iter().filter(|f| f.0 == bot);
        let since = ms - own.next().expect("failed first").1;
        assert!(turn.contains(&since), "{failed:?} {waits:?}");
    }
    // The squad without the job has its place beyond the gate too, and goes on
    // to the next one instead of waiting.
    let mut other = records(&e, "bot_objective_waiting");
    other.retain(|r| r["squad_index"] == 1 && r["destination_role"] != "operator");
    assert_eq!(other[0]["reason"], "navmesh_ground_segment_incomplete");
    assert_eq!(other[1]["attempt"], 1, "{other:?}");
    assert!(waits.iter().all(|w| w["squad_index"] == 0));
    // The gate falls: they are sent to their places beyond it.
    let mesh = e.navmesh_world.clone().unwrap();
    crate::navmesh_structure_gates::install_now(&mesh, None).unwrap();
    for ms in (2000..3000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    // (The fixture has two places for the three of them.)
    let sent = supporters(&e);
    assert!(
        sent.iter().any(|g| g.is_some_and(|g| g[0] > 51.)),
        "{sent:?}"
    );
    assert!(
        sent.iter().all(|g| g.is_none_or(|g| g[0] > 51.)),
        "{sent:?}"
    );
}

#[test]
fn a_supporter_that_resumes_its_walk_to_the_gate_still_goes_on_once_it_is_open() {
    let mut e = behind_a_gate(true);
    for ms in (100..2000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let spots = supporters(&e);
    assert_eq!(records(&e, "bot_breach_wait").len(), 2);
    // One ends a segment of its way to the spot, the other one is revived.
    let bots = e.bot_registry.bots.values_mut();
    let mut own = bots.filter(|b| b.target.squad.squad_index() == 0 && !b.task.operator);
    let walker = own.next().unwrap();
    walker.task.goal = Some(walker.target.runtime.unwrap().position);
    walker.task.continuing = true;
    let revived = own.next().unwrap();
    revived
        .task
        .resume_after_supply(Duration::from_millis(2000));
    for ms in (2000..3000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    assert_eq!(records(&e, "bot_objective_segment_complete").len(), 1);
    assert_eq!(supporters(&e), spots, "on their way again");
    assert_eq!(records(&e, "bot_breach_wait").len(), 2, "to the old spots");
    let mesh = e.navmesh_world.clone().unwrap();
    crate::navmesh_structure_gates::install_now(&mesh, None).unwrap();
    for ms in (3000..4000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let sent = supporters(&e);
    assert!(
        sent.iter().all(|g| g.is_none_or(|g| g[0] > 51.)),
        "{sent:?}"
    );
    assert!(sent.iter().any(Option::is_some), "{sent:?}");
}

#[test]
fn a_supporter_already_at_the_gate_stays_there() {
    let mut e = behind_a_gate(true);
    // The spots before the gate are less than 5 m nearer to PLANTED.
    let mut n = 0.;
    for bot in e.bot_registry.bots.values_mut() {
        if bot.target.squad.squad_index() == 0 {
            n += 1.;
            let runtime = bot.target.runtime.as_mut().unwrap();
            let motion = runtime.physics_motion.as_mut().unwrap();
            motion.position[0] = 46.;
            motion.position[2] = 57. + 2. * n;
            runtime.position.x = 46.;
            runtime.position.z = motion.position[2] as f32;
        }
    }
    for ms in (100..2000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let sent = supporters(&e);
    assert!(
        sent.iter().all(|g| g.is_some_and(|g| g[0] == 46.)),
        "{sent:?}"
    );
    assert_eq!(failed_searches(&e).len(), 2, "one for each");
}

#[test]
fn without_a_job_a_standing_gate_is_tried_again_as_before() {
    let mut e = behind_a_gate(false);
    for ms in (100..2000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    assert!(records(&e, "bot_breach_wait").is_empty());
    assert!(failed_searches(&e).len() > 2);
    assert!(supporters(&e).iter().all(Option::is_none));
}

#[test]
fn the_guards_of_a_charge_behind_a_gate_try_their_next_places() {
    let mut e = behind_a_gate(true);
    plan_tick(&mut e, 100);
    let world = e.objective_world.as_mut().unwrap();
    world
        .development_arm(PLANTED, Duration::from_millis(120))
        .unwrap();
    for ms in (150..15_000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let guards = |op: &str| -> Vec<_> {
        let mut of = records(&e, op);
        of.retain(|r| r["destination_role"] == "armed_guard" && r["squad_index"] == 0);
        of
    };
    let failed = guards("bot_objective_waiting");
    let shut = |r: &&serde_json::Value| r["reason"] == "navmesh_ground_segment_incomplete";
    assert!(failed.iter().any(|r| shut(&r)), "{failed:?}");
    assert!(guards("bot_breach_wait").is_empty());
    // Part of the ring round the charge lies on this side of the gate.
    let center = 60.;
    for bot in e.bot_registry.bots.values() {
        if bot.target.squad.squad_index() == 0 && bot.task.armed.is_some() {
            let goal = bot.task.role_goal.expect("a place on the ring");
            let from = (f64::from(goal.x) - center).hypot(f64::from(goal.z) - center);
            assert!(goal.x < 50. && from <= 14.5, "{goal:?}");
        }
    }
    assert!(!guards("bot_objective_task").is_empty());
}

/// The floor's navmesh in two parts with a strip between them that no drop
/// crosses, the way a missing drop leaves it.
fn on_two_islands() -> Engine<Vec<u8>> {
    let mut e = behind_a_gate(true);
    let mut walk = Vec::new();
    let mut triangles = Vec::new();
    for (west, east) in [(1., 48.), (52., 119.)] {
        let n = walk.len() as u32;
        walk.extend([
            [west, 0., 1.],
            [east, 0., 1.],
            [east, 0., 119.],
            [west, 0., 119.],
        ]);
        triangles.extend([[n, n + 2, n + 1], [n, n + 3, n + 2]]);
    }
    let world = e.collision_world.as_ref().unwrap();
    let artifact = navmesh::bake(navmesh::BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: "synthetic_arena".into(),
        world_sha256: world.source_sha256().into(),
        geometry_sha256: crate::bot_armed_objectives::tests::geometry_hash(&walk, &triangles),
        bounds: navmesh::Bounds {
            min: [-1., -1., -1.],
            max: [121., 4., 121.],
        },
        physics_regions: world.metadata().physics_regions.clone(),
        vertices: walk.iter().map(|p| p.map(|x| x as f32)).collect(),
        triangles,
    })
    .unwrap();
    let mesh = navmesh::NavMesh::load(artifact, world.source_sha256(), "synthetic_arena").unwrap();
    e.navmesh_world = None;
    e.with_navmesh_world(mesh)
}

#[test]
fn a_supporter_with_no_drop_to_its_place_tries_the_next_one_as_before() {
    let mut e = on_two_islands();
    for ms in (100..19_000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    let failed = records(&e, "bot_objective_waiting");
    let without_drop = |r: &&serde_json::Value| {
        r["squad_index"] == 0
            && r["destination_role"] != "operator"
            && r["reason"] == "navmesh_no_survivable_drop_route"
    };
    assert!(failed.iter().filter(without_drop).count() > 4, "{failed:?}");
    assert!(records(&e, "bot_breach_wait").is_empty());
    assert!(records(&e, "bot_objective_fallback").is_empty());
    for ms in (19_000..23_000).step_by(50) {
        plan_tick(&mut e, ms);
    }
    assert!(!records(&e, "bot_objective_fallback").is_empty());
}
