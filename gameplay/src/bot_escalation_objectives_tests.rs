//! SYNTHETIC Escalation boards: three teams, objectives 10 (A), 11 (B),
//! 12 (C) and 13 (D). No game data.
use super::*;
use protocol::ObjectiveInteractionKind::{Activate, Deactivate};

const A: u16 = 10;
const B: u16 = 11;
const C: u16 = 12;
const DO: u16 = 13;

fn point(objective: u16) -> Point {
    Point {
        objective,
        center: [f32::from(objective), 0., 5.],
        owner: None,
        capturing: None,
        locked: false,
        neutral_capture: false,
    }
}

/// The start of a round: A, B, C neutral; D locked with no owner.
fn start() -> Board {
    Board {
        points: [
            point(A),
            point(B),
            point(C),
            Point {
                locked: true,
                ..point(DO)
            },
        ],
        points_left: PerTeam::from([800, 800, 800]),
    }
}

fn owned(mut board: Board, index: usize, team: u8) -> Board {
    board.points[index].owner = Some(team);
    board
}

/// Team `holder` escalated: A–C locked with their owners, D open for it.
fn escalated(holder: u8) -> Board {
    let mut board = owned(owned(owned(start(), 0, holder), 1, holder), 2, 1);
    for p in &mut board.points[..3] {
        p.locked = true;
    }
    board.points[3].locked = false;
    board.points[3].owner = Some(holder);
    board
}

#[test]
fn at_the_start_every_team_goes_for_the_neutral_points() {
    let board = start();
    assert_eq!(board.validate(), Ok(()));
    assert_eq!(board.holder(), None);
    for team in 0..3 {
        assert_eq!(
            board.goals(team),
            [Goal::Capture(A), Goal::Capture(B), Goal::Capture(C)]
        );
        // A team's squads spread over its goals: slot k takes goal k mod 3.
        let squads: Vec<_> = (0..4)
            .map(|slot| board.squad_goal(u16::from(team) * 16 + slot))
            .collect();
        assert_eq!(
            squads,
            [
                Some(Goal::Capture(A)),
                Some(Goal::Capture(B)),
                Some(Goal::Capture(C)),
                Some(Goal::Capture(A)),
            ]
        );
        for objective in [A, B, C] {
            assert_eq!(board.interaction(objective, team), Some(Activate));
        }
        // Nobody interacts with a locked D.
        assert_eq!(board.interaction(DO, team), None);
    }
    // No fourth team, no squad beyond the third team's.
    assert!(board.goals(3).is_empty());
    assert_eq!(board.squad_goal(48), None);
}

#[test]
fn neutral_points_come_before_enemy_points_and_the_leader_is_hit_first() {
    // Team 1 holds A, team 2 holds C; team 2 is closer to winning.
    let mut board = owned(owned(start(), 0, 1), 2, 2);
    board.points_left = PerTeam::from([800, 700, 650]);
    // Team 0: neutral B first, then C (team 2 has fewer points left), then A.
    assert_eq!(
        board.goals(0),
        [Goal::Capture(B), Goal::Capture(C), Goal::Capture(A)]
    );
    // Team 1 goes for B, then the other team's C, and guards its own A.
    assert_eq!(
        board.goals(1),
        [Goal::Capture(B), Goal::Capture(C), Goal::Defend(A)]
    );
    assert_eq!(
        board.goals(2),
        [Goal::Capture(B), Goal::Capture(A), Goal::Defend(C)]
    );
    // Any team other than the owner captures an owned point directly; the
    // owner has nothing to do on it while nobody is capturing.
    assert_eq!(board.interaction(A, 0), Some(Activate));
    assert_eq!(board.interaction(A, 2), Some(Activate));
    assert_eq!(board.interaction(A, 1), None);
    // Equal points left: A, B, C order.
    board.points_left = PerTeam::from([800, 800, 800]);
    assert_eq!(
        board.goals(0),
        [Goal::Capture(B), Goal::Capture(A), Goal::Capture(C)]
    );
}

#[test]
fn a_team_defends_its_point_first_while_another_team_captures_it() {
    let mut board = owned(start(), 1, 2);
    board.points[1].capturing = Some(0);
    assert_eq!(board.validate(), Ok(()));
    assert_eq!(
        board.goals(2),
        [Goal::Defend(B), Goal::Capture(A), Goal::Capture(C)]
    );
    // Either other team stops the capture; the capturing team keeps going.
    assert_eq!(board.interaction(B, 2), Some(Deactivate));
    assert_eq!(board.interaction(B, 0), Some(Activate));
    assert_eq!(board.interaction(B, 1), Some(Deactivate));
    // A capture of a neutral point by one team.
    board.points[0].capturing = Some(1);
    assert_eq!(board.interaction(A, 1), Some(Activate));
    assert_eq!(board.interaction(A, 0), Some(Deactivate));
    assert_eq!(board.interaction(A, 2), Some(Deactivate));
}

#[test]
fn after_an_escalation_the_holder_defends_d_and_the_others_attack_it() {
    let mut board = escalated(1);
    assert_eq!(board.validate(), Ok(()));
    assert_eq!(board.holder(), Some(1));
    assert_eq!(board.goals(1), [Goal::Defend(DO)]);
    assert_eq!(board.goals(0), [Goal::Capture(DO)]);
    assert_eq!(board.goals(2), [Goal::Capture(DO)]);
    for slot in 0..4 {
        assert_eq!(board.squad_goal(slot), Some(Goal::Capture(DO)));
        assert_eq!(board.squad_goal(16 + slot), Some(Goal::Defend(DO)));
        assert_eq!(board.squad_goal(32 + slot), Some(Goal::Capture(DO)));
    }
    // The locked sub-objectives take no interaction from anyone.
    for team in 0..3 {
        for objective in [A, B, C] {
            assert_eq!(board.interaction(objective, team), None);
        }
    }
    assert_eq!(board.interaction(DO, 0), Some(Activate));
    assert_eq!(
        board.interaction(DO, 1),
        None,
        "the holder cannot capture D"
    );
    board.points[3].capturing = Some(2);
    assert_eq!(board.interaction(DO, 1), Some(Deactivate));
    assert_eq!(board.interaction(DO, 2), Some(Activate));
    assert_eq!(board.interaction(DO, 0), Some(Deactivate));
}

#[test]
fn after_d_is_captured_every_team_goes_back_to_the_sub_objectives() {
    // The reset: A–C neutral and open, D locked keeping its last owner.
    let mut board = start();
    board.points[3].owner = Some(2);
    board.points_left = PerTeam::from([800, 770, 770]);
    assert_eq!(board.holder(), None);
    for team in 0..3 {
        assert_eq!(
            board.goals(team),
            [Goal::Capture(A), Goal::Capture(B), Goal::Capture(C)]
        );
        assert_eq!(board.interaction(DO, team), None);
    }
}

#[test]
fn boards_the_rules_could_not_commit_are_refused() {
    let refused = |edit: &dyn Fn(&mut Board)| {
        let mut board = start();
        edit(&mut board);
        board.validate()
    };
    let error = Err("invalid_bot_escalation_board");
    assert_eq!(refused(&|b| b.points[1].objective = A), error);
    assert_eq!(refused(&|b| b.points[0].owner = Some(3)), error);
    assert_eq!(refused(&|b| b.points[0].capturing = Some(3)), error);
    assert_eq!(
        refused(&|b| {
            b.points[0].owner = Some(1);
            b.points[0].capturing = Some(1);
        }),
        error
    );
    assert_eq!(refused(&|b| b.points[3].capturing = Some(0)), error);
    assert_eq!(refused(&|b| b.points[2].center[1] = f32::NAN), error);
    // Two teams are a valid board shape; the world decides the count.
    assert_eq!(
        refused(&|b| b.points_left = PerTeam::from([800, 800])),
        Ok(())
    );
    assert_eq!(
        refused(&|b| {
            b.points_left = PerTeam::from([800, 800]);
            b.points[0].owner = Some(2);
        }),
        error
    );
}

#[test]
fn the_world_sends_its_squads_where_the_board_says() {
    let mut engine = crate::bot_registry::three_team_tests::engine("Escalation Goals");
    assert_eq!(engine.bot_escalation_board(), None);
    // A two-team board is refused by a three-team world.
    let mut two = start();
    two.points_left = PerTeam::from([800, 800]);
    assert_eq!(
        engine.set_bot_escalation_board(Some(two)),
        Err("bot_escalation_board_team_count")
    );
    let mut bad = start();
    bad.points[0].owner = Some(7);
    assert_eq!(
        engine.set_bot_escalation_board(Some(bad)),
        Err("invalid_bot_escalation_board")
    );
    assert_eq!(engine.bot_escalation_board(), None);

    engine
        .set_bot_escalation_board(Some(owned(start(), 1, 2)))
        .unwrap();
    // Squad lanes come from the board; the third team's squads are 32..36.
    assert_eq!(engine.bot_squad_lane(0), Some(A));
    assert_eq!(engine.bot_squad_lane(1), Some(C));
    assert_eq!(engine.bot_squad_lane(32), Some(A));
    assert_eq!(engine.bot_squad_lane(34), Some(B));
    assert_eq!(engine.bot_squad_current_objective(33), Some(C));
    // Centres and owners come from the board: B is team 2's, A nobody's.
    assert_eq!(engine.bot_objective_center(B), Some(([11., 0., 5.], 2)));
    assert_eq!(
        engine.bot_objective_center(A),
        Some(([10., 0., 5.], NO_OWNER))
    );
    assert_eq!(engine.bot_objective_center(99), None);

    engine.set_bot_escalation_board(Some(escalated(0))).unwrap();
    assert_eq!(engine.bot_squad_lane(0), Some(DO));
    assert_eq!(engine.bot_objective_center(DO).unwrap().1, 0);
    assert_eq!(engine.bot_escalation_goal(17), Some(Goal::Capture(DO)));
    assert_eq!(engine.bot_escalation_goal(3), Some(Goal::Defend(DO)));
    // The board ends with the bot world.
    engine.clear_bot_world();
    assert_eq!(engine.bot_escalation_board(), None);
    engine.set_bot_escalation_board(Some(start())).unwrap();
    engine.set_bot_escalation_board(None).unwrap();
    assert_eq!(engine.bot_squad_lane(0), None);
}

#[test]
fn escalation_operators_follow_the_board_not_the_authored_owner() {
    // B as an authored capture point "owned" by team 1.
    let catalog = objective_catalog::ObjectiveCatalog::from_json(
        &json!({"schema_version":1,"format":"mag_retail_objective_catalog","application_id":20231,
        "protocol":protocol::ProtocolInfo::RETAIL_PROTOCOL,"game_type":0,"map_name":"synthetic_arena",
        "entity_family":12,"network_type":12,
        "source":{"authored_catalog_sha256":"0".repeat(64),"binding_capture_sha256":"1".repeat(64),
            "startup_proof_sha256":"2".repeat(64),"source_image_sha256":"3".repeat(64),
            "capture_qualification":"bounded_concurrent_token_slot_capture"},
        "objects":[{"token":format!("0x{B:08x}"),"object_index":B,"initial_state":1,
            "interaction":{"owner_team":1,"activate_ms":100,"complete_ms":20_000,"deactivate_ms":100,
                "can_deactivate":true,"position":[11.,0.,5.],"trigger_count":1,
                "maximum_distance_m":3.,"distance_policy":"development_point_distance"}}],
        "squads":(0..2u16).flat_map(|team| (0..4u16).map(move |slot| json!({"team":team,
            "squad_index":team*16+slot,"initial_objective_index":B,
            "authored_objectives":[{"object_index":B,"order":1}]})))
            .collect::<Vec<_>>()})
        .to_string(),
    )
    .unwrap();
    let world = objective_control::ObjectiveWorld::new(&catalog);
    let object = &catalog.objects[0];
    let state = replication::ObjectiveState::Deactivated;
    let kind = |board: Option<&Board>, team| {
        crate::bot_objectives::mode_operator_action(board, object, state, team, &world)
            .map(|(kind, _)| kind)
    };
    // The authored owner (team 1) has no say: team 2 owns B now.
    let board = owned(start(), 1, 2);
    assert_eq!(kind(Some(&board), 1), Some(Activate));
    assert_eq!(kind(Some(&board), 0), Some(Activate));
    assert_eq!(kind(Some(&board), 2), None);
    // Without a board, or for an objective not on it, the authored rule stands.
    for team in 0..2 {
        let authored = crate::bot_objectives::operator_action(object, state, team, &world)
            .map(|(kind, _)| kind);
        assert_eq!(kind(None, team), authored);
        let mut elsewhere = start();
        elsewhere.points[1].objective = 99;
        assert_eq!(kind(Some(&elsewhere), team), authored);
    }
    assert_eq!(kind(None, 1), None);
    assert_eq!(kind(None, 0), Some(Activate));
}

#[test]
fn the_board_follows_the_escalation_rules() {
    use crate::escalation_rules::tests::{A as TA, B as TB, C as TC, D as TD, actor, capture};
    let config = crate::escalation_config::tests::config();
    let place = |token: crate::escalation_config::Token| {
        [(TA, A), (TB, B), (TC, C), (TD, DO)]
            .into_iter()
            .find(|(t, _)| *t == token)
            .map(|(_, objective)| (objective, [f32::from(objective), 0., 5.]))
    };
    let mut game = crate::escalation_rules::Escalation::new(&config);
    game.start(0).unwrap();
    let board = Board::from_escalation(&game, &config, place).unwrap();
    assert_eq!(board.points, start().points);
    assert_eq!(board.points_left, [800, 800, 800]);
    // A capture in progress by team 2.
    game.request(
        TA,
        crate::escalation_objectives::Action::Capture,
        actor(5, 2),
        true,
        1_000,
    )
    .unwrap();
    let board = Board::from_escalation(&game, &config, place).unwrap();
    assert_eq!(board.points[0].capturing, Some(2));
    assert_eq!(board.interaction(A, 2), Some(Activate));
    assert_eq!(board.interaction(A, 0), Some(Deactivate));
    // Team 1 takes A and B: it escalates; D opens for it after its delay.
    let mut game = crate::escalation_rules::Escalation::new(&config);
    game.start(0).unwrap();
    capture(&mut game, TA, actor(1, 1), 0);
    capture(&mut game, TB, actor(2, 1), 30_000);
    game.tick(120_000, |_| true);
    let board = Board::from_escalation(&game, &config, place).unwrap();
    assert!(board.points[..3].iter().all(|p| p.locked));
    assert_eq!(board.holder(), Some(1), "{board:?}");
    assert_eq!(board.goals(1), [Goal::Defend(DO)]);
    assert_eq!(board.goals(0), [Goal::Capture(DO)]);
    assert_eq!(board.goals(2), [Goal::Capture(DO)]);
    // Team 0 captures D: everyone goes back to A, B and C.
    capture(&mut game, TD, actor(3, 0), 130_000);
    game.tick(200_000, |_| true);
    let board = Board::from_escalation(&game, &config, place).unwrap();
    assert_eq!(board.holder(), None);
    for team in 0..3 {
        assert_eq!(
            board.goals(team),
            [Goal::Capture(A), Goal::Capture(B), Goal::Capture(C)]
        );
    }
    // A point the world cannot place is refused.
    assert_eq!(
        Board::from_escalation(&game, &config, |_| None).err(),
        Some("bot_escalation_point_unplaced")
    );
}
