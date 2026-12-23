use super::*;

const FIRST: Option<Life> = Some(Life {
    round: 1,
    generation: 1,
});
const IDLE: Report = Report {
    may_have_moved: false,
    state: None,
    controls: [None; 5],
    launched: false,
};
const POSITION: Report = Report {
    may_have_moved: true,
    ..IDLE
};
fn state(state: u8) -> Report {
    Report {
        state: Some(state),
        ..IDLE
    }
}
fn control(which: usize, value: u32) -> Report {
    let mut report = IDLE;
    report.controls[which] = Some(value);
    report
}
const YAW: usize = 1;

#[derive(Default)]
struct Player {
    watch: Option<Watch>,
    now: u64,
}
impl Player {
    /// Spawns; the update that arrives with the spawn is not counted.
    fn spawned() -> Self {
        let mut player = Self::default();
        assert_eq!(player.send(FIRST, false, IDLE, 0), None);
        player
    }
    fn send(
        &mut self,
        life: Option<Life>,
        mounted: bool,
        report: Report,
        after: u64,
    ) -> Option<Finding> {
        self.now += after;
        let now = Duration::from_millis(self.now);
        Watch::observe(&mut self.watch, life, mounted, report, now)
    }
    /// Spawns and looks around, without a position.
    fn spawned_and_turning() -> Self {
        let mut player = Self::spawned();
        assert_eq!(player.send(FIRST, false, control(YAW, 300), 0), None);
        assert_eq!(player.send(FIRST, false, control(YAW, 301), 0), None);
        player
    }
    /// Idle updates at the client's resting rate; the findings they caused.
    fn idle(&mut self, count: usize) -> Vec<Finding> {
        (0..count)
            .filter_map(|_| self.send(FIRST, false, IDLE, 1050))
            .collect()
    }
}
fn rules(findings: &[Finding]) -> Vec<Rule> {
    findings.iter().map(|finding| finding.rule).collect()
}

#[test]
fn an_active_life_without_a_position_is_reported_once_after_five_seconds() {
    let mut player = Player::spawned_and_turning();
    assert_eq!(player.idle(4), []);
    let finding = player.send(FIRST, false, IDLE, 1050).unwrap();
    assert_eq!(finding.rule, Rule::NoPositionSinceSpawn);
    assert_eq!((finding.held.as_millis(), finding.updates), (5250, 7));
    // Neither more of the same nor a jump that never lands adds a record.
    assert_eq!(player.send(FIRST, false, state(11), 50), None);
    assert_eq!(player.idle(60), []);
    // The next life is judged on its own.
    let second = Some(Life {
        round: 1,
        generation: 2,
    });
    player.send(second, false, IDLE, 1050);
    player.send(second, false, state(11), 0);
    let again = (0..6)
        .filter_map(|_| player.send(second, false, IDLE, 1050))
        .collect::<Vec<_>>();
    assert_eq!(rules(&again), [Rule::NoPositionSinceSpawn]);
}

#[test]
fn a_new_round_starts_a_new_life_with_the_same_generation() {
    let mut player = Player::spawned();
    player.send(FIRST, false, POSITION, 150);
    let next = Some(Life {
        round: 2,
        generation: 1,
    });
    player.send(next, false, IDLE, 1050);
    player.send(next, false, state(11), 0);
    let findings = (0..6)
        .filter_map(|_| player.send(next, false, IDLE, 1050))
        .collect::<Vec<_>>();
    assert_eq!(rules(&findings), [Rule::NoPositionSinceSpawn]);
}

#[test]
fn a_player_who_settles_and_then_stands_still_is_healthy() {
    let mut player = Player::spawned();
    assert_eq!(player.send(FIRST, false, POSITION, 150), None);
    assert_eq!(player.idle(600), []);
}

#[test]
fn a_jump_that_never_lands_is_reported() {
    let mut player = Player::spawned();
    player.send(FIRST, false, POSITION, 150);
    assert_eq!(player.send(FIRST, false, state(11), 50), None);
    let findings = player.idle(20);
    assert_eq!(rules(&findings), [Rule::StuckInJumpfall]);
    assert_eq!(findings[0].held.as_millis(), 5250);
}

#[test]
fn landing_or_falling_with_positions_is_healthy() {
    let mut player = Player::spawned();
    player.send(FIRST, false, POSITION, 150);
    // An ordinary jump.
    player.send(FIRST, false, state(11), 50);
    player.send(FIRST, false, POSITION, 400);
    player.send(FIRST, false, state(1), 400);
    assert_eq!(player.idle(20), []);
    // A long drop keeps reporting where it is.
    player.send(FIRST, false, state(11), 50);
    for _ in 0..200 {
        assert_eq!(player.send(FIRST, false, POSITION, 50), None);
    }
    player.send(FIRST, false, state(1), 50);
    assert_eq!(player.idle(20), []);
}

#[test]
fn the_dead_the_downed_and_the_deploy_screen_are_not_watched() {
    let mut player = Player::default();
    for _ in 0..60 {
        assert_eq!(player.send(None, false, IDLE, 1050), None);
    }
    // Downed for a while in a life without a position, then revived: the
    // clocks start again at the revive, and so does the search for input.
    let mut player = Player::spawned_and_turning();
    assert_eq!(player.idle(4), []);
    for _ in 0..20 {
        assert_eq!(player.send(None, false, control(YAW, 9), 1050), None);
    }
    assert_eq!(player.send(FIRST, false, control(YAW, 302), 1050), None);
    assert_eq!(player.idle(10), []);
    let finding = player.send(FIRST, false, control(YAW, 303), 1050).unwrap();
    assert_eq!(finding.rule, Rule::NoPositionSinceSpawn);
    assert_eq!(finding.held.as_millis(), 12_600);
}

#[test]
fn a_seat_ends_the_spawn_rule_and_the_jump() {
    let mut player = Player::spawned();
    player.send(FIRST, false, state(11), 50);
    for _ in 0..60 {
        assert_eq!(player.send(FIRST, true, IDLE, 1050), None);
    }
    assert_eq!(player.idle(20), []);
    // A jump after leaving the seat is still watched.
    player.send(FIRST, false, state(11), 50);
    assert_eq!(rules(&player.idle(20)), [Rule::StuckInJumpfall]);
}

#[test]
fn silence_is_not_standing_still() {
    // Too few updates, each after a long pause.
    let mut player = Player::spawned_and_turning();
    for _ in 0..20 {
        assert_eq!(player.send(FIRST, false, IDLE, 6000), None);
        assert_eq!(player.idle(2), []);
    }
    // The clock counts from the end of the pause.
    player.send(FIRST, false, IDLE, 6000);
    assert_eq!(player.idle(4), []);
    assert_eq!(rules(&player.idle(1)), [Rule::NoPositionSinceSpawn]);
    // The same for a jump cut off by a network stall.
    let mut player = Player::spawned();
    player.send(FIRST, false, POSITION, 150);
    player.send(FIRST, false, state(11), 50);
    assert_eq!(player.send(FIRST, false, IDLE, 60_000), None);
    assert_eq!(player.send(FIRST, false, state(1), 50), None);
    assert_eq!(player.idle(20), []);
}

#[test]
fn a_player_who_does_nothing_gets_the_weaker_rule_later() {
    let mut player = Player::spawned();
    // What clients report by themselves: a value once, the same value again,
    // and states that need no input.
    for which in 0..5 {
        player.send(FIRST, false, control(which, 7), 0);
        player.send(FIRST, false, control(which, 7), 0);
    }
    player.send(FIRST, false, state(1), 0);
    player.send(FIRST, false, state(27), 0);
    assert_eq!(player.idle(28), []);
    let finding = player.send(FIRST, false, IDLE, 1050).unwrap();
    assert_eq!(finding.rule, Rule::NoPositionWhileIdle);
    assert_eq!(finding.held.as_millis(), 30_450);
    assert_eq!(player.idle(200), []);
    // Input later in the same life settles the doubt, once.
    let finding = player.send(FIRST, false, control(YAW, 8), 50).unwrap();
    assert_eq!(finding.rule, Rule::NoPositionSinceSpawn);
    player.send(FIRST, false, state(11), 50);
    assert_eq!(player.idle(200), []);
}

#[test]
fn every_sign_of_input_counts() {
    let launched = Report {
        launched: true,
        ..IDLE
    };
    let mut signs = vec![vec![launched], vec![state(11)]];
    signs.extend((0..5).map(|which| vec![control(which, 7), control(which, 8)]));
    for sign in signs {
        let mut player = Player::spawned();
        for report in &sign {
            assert_eq!(player.send(FIRST, false, *report, 0), None);
        }
        let findings = player.idle(60);
        assert_eq!(rules(&findings), [Rule::NoPositionSinceSpawn], "{sign:?}");
        assert_eq!(findings[0].held.as_millis(), 5250);
    }
}

#[test]
fn a_value_from_before_the_spawn_is_not_compared() {
    // The client's first aim in a life differs from its last one before it.
    let mut player = Player::default();
    player.send(None, false, control(YAW, 100), 0);
    player.send(FIRST, false, control(YAW, 200), 50);
    player.send(FIRST, false, control(YAW, 620), 50);
    assert_eq!(rules(&player.idle(60)), [Rule::NoPositionWhileIdle]);
}
