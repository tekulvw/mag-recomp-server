//! SYNTHETIC passage-holder stall regressions. A bot holding a drop
//! passage's permit can freeze where no release rule lets it go: part way
//! down its drop, or holding the permit before entry in a state the
//! pre-entry stall does not cover. It then held the passage forever and every
//! bot behind it waited; a live Domination pad's passage was held like this
//! for 410 s. No game catalogs, meshes or captures.
use super::*;

const PASSAGE: u32 = 7;

fn passage(launch: [f64; 3], landing: [f64; 3], phase: DropPhase) -> DropPassage {
    let body = bot_physics::Body::default();
    DropPassage {
        id: PASSAGE,
        launch,
        landing,
        protected_bounds: crate::actor_collision::Bounds::body(launch, body)
            .union(crate::actor_collision::Bounds::body(landing, body)),
        phase,
        distance_to_launch: 0.,
        route_distance_to_launch: 0.,
    }
}

fn holder(engine: &Engine<Vec<u8>>, id: u16, passage: DropPassage, entered: bool) -> PassageOwner {
    let r = engine.bot_registry.bots[&id].target.runtime.unwrap();
    PassageOwner {
        life: PassageLife {
            id,
            generation: r.generation,
        },
        supply_owner: None,
        passage,
        last_position: r.position,
        progress_at: Duration::ZERO,
        entered,
        cert_started: entered,
    }
}

fn autonomous(engine: &mut Engine<Vec<u8>>) {
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.autonomous = true;
    config.objective_policy = Some(crate::bot_objectives::ObjectivePolicy::bundled());
}

fn rows(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    String::from_utf8_lossy(&engine.writer)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["op"] == op)
        .collect()
}

fn holds(engine: &Engine<Vec<u8>>, id: u16) -> bool {
    engine
        .bot_registry
        .drop_queues
        .get(&PASSAGE)
        .is_some_and(|q| q.holders().any(|o| o.life.id == id))
}

/// An owner frozen inside its passage, and a convoy member frozen behind
/// it, each give the permit up after `PASSAGE_STALL`, not before; the bot
/// is re-planned from where it stands and the passage is free.
#[test]
fn a_holder_frozen_inside_its_passage_gives_the_permit_up() {
    let mut engine = identity_tests::populated_engine("Synthetic Frozen Holder");
    autonomous(&mut engine);
    let ids: Vec<u16> = engine.bot_registry.bots.keys().copied().collect();
    let (a, b) = (ids[0], ids[1]);
    let p = passage([4., 3., 4.], [4., 0., 8.], DropPhase::Traversing);
    let owner = holder(&engine, a, p, true);
    let member = holder(&engine, b, p, true);
    engine.bot_registry.drop_queues.insert(
        PASSAGE,
        PassageQueue {
            owner: Some(owner),
            departing: vec![member],
            ..Default::default()
        },
    );
    let just_before = PASSAGE_STALL - Duration::from_millis(50);
    engine.tick_drop_admissions(just_before, 1).unwrap();
    assert!(holds(&engine, a) && holds(&engine, b));
    engine.tick_drop_admissions(PASSAGE_STALL, 1).unwrap();
    assert!(!holds(&engine, a) && !holds(&engine, b));
    let released: BTreeSet<_> = rows(&engine, "bot_drop_admission")
        .into_iter()
        .filter(|row| row["action"] == "released")
        .map(|row| {
            assert_eq!(row["reason"], "stalled_in_passage");
            row["object_index"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(released, [u64::from(a), u64::from(b)].into());
    let recoveries = rows(&engine, "bot_drop_owner_recovery");
    assert_eq!(recoveries.len(), 2);
    assert!(recoveries.iter().all(|row| row["entered"] == true));
    // The two never end up placed on the same landing.
    assert!(
        recoveries
            .iter()
            .filter(|row| row["placed"] == true)
            .count()
            <= 1
    );
    for id in [a, b] {
        let bot = &engine.bot_registry.bots[&id];
        assert!(bot.target.pending_move.is_none() && bot.drop_queue_passage.is_none());
        assert!(matches!(
            bot.target.runtime.unwrap().phase,
            BotPhase::Complete
        ));
    }
}

/// An owner holding its permit before entry where the pre-entry stall
/// cannot release it (it is not standing on supported ground) gives it up
/// after `PERMIT_STALL`.
#[test]
fn a_permit_held_before_entry_is_given_up_after_the_permit_stall() {
    let mut engine = identity_tests::populated_engine("Synthetic Stuck Permit");
    autonomous(&mut engine);
    let a = *engine.bot_registry.bots.keys().next().unwrap();
    let bot = engine.bot_registry.bots.get_mut(&a).unwrap();
    let mut runtime = bot.target.runtime.unwrap();
    // Unsupported: no rule before this one lets an unentered owner go.
    runtime.physics_motion = None;
    bot.target.runtime = Some(runtime);
    let p = passage([4., 3., 4.], [4., 0., 8.], DropPhase::Approaching);
    bot.drop_queue_passage = Some(p);
    let owner = holder(&engine, a, p, false);
    engine.bot_registry.drop_queues.insert(
        PASSAGE,
        PassageQueue {
            owner: Some(owner),
            ..Default::default()
        },
    );
    engine
        .tick_drop_admissions(PASSAGE_STALL + Duration::from_secs(5), 1)
        .unwrap();
    assert!(holds(&engine, a), "only an entered holder goes at 20 s");
    engine.tick_drop_admissions(PERMIT_STALL, 1).unwrap();
    assert!(!holds(&engine, a));
    assert!(
        rows(&engine, "bot_drop_admission").iter().any(|row| {
            row["action"] == "released" && row["reason"] == "stalled_holding_permit"
        })
    );
}

/// A bot frozen part way down a drop (on the edge of a raised slab) is
/// placed on the drop's landing, on the ground below, when a body fits
/// there; with another bot standing on the landing it stays where it is.
#[test]
fn a_holder_frozen_part_way_down_is_placed_on_a_free_landing() {
    for occupied in [false, true] {
        let (mut engine, a) = crate::bot_objectives::offmesh_stop_tests::slab_engine(10.4);
        autonomous(&mut engine);
        let landing = [6., 0., 15.];
        let p = passage([10.4, 3., 15.], landing, DropPhase::Traversing);
        let owner = holder(&engine, a, p, true);
        engine.bot_registry.drop_queues.insert(
            PASSAGE,
            PassageQueue {
                owner: Some(owner),
                ..Default::default()
            },
        );
        if occupied {
            let other = *engine
                .bot_registry
                .bots
                .keys()
                .find(|&&id| id != a)
                .unwrap();
            let bot = engine.bot_registry.bots.get_mut(&other).unwrap();
            let mut runtime = bot.target.runtime.unwrap();
            let mut motion = bot_physics::Motion::new(landing);
            motion.grounded = true;
            runtime.physics_motion = Some(motion);
            runtime.position = replication::CharacterPosition {
                x: 6.,
                y: 0.,
                z: 15.,
            };
            bot.target.runtime = Some(runtime);
        }
        let before = engine.bot_registry.bots[&a]
            .target
            .runtime
            .unwrap()
            .physical_position();
        engine.tick_drop_admissions(PASSAGE_STALL, 1).unwrap();
        assert!(!holds(&engine, a));
        let row = rows(&engine, "bot_drop_owner_recovery").pop().unwrap();
        let now_at = engine.bot_registry.bots[&a].target.runtime.unwrap();
        let p = now_at.physical_position();
        if occupied {
            assert_eq!(row["placed"], false, "{row}");
            assert_eq!(p, before);
        } else {
            assert_eq!(row["placed"], true, "{row}");
            assert!(
                (p[0] - 6.).abs() < 0.05 && (p[2] - 15.).abs() < 0.05,
                "{p:?}"
            );
            assert!(
                p[1].abs() < 0.2 && now_at.physics_motion.unwrap().grounded,
                "{p:?}"
            );
        }
    }
}
