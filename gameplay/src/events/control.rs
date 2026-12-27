//! Native control event planning; authoritative state is read-only.
use super::*;

pub(super) fn time_request<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::TimeRequest,
) -> Result<Value, &'static str> {
    let now = ctx.now;
    let response = protocol::TimeResponse {
        server_time_ms: now.as_millis() as u32,
        client_time_ms: request.client_time_ms,
    };
    plan.outgoing = Some(response.encode_with_profile(ctx.engine.wire_profile));
    Ok(
        json!({"type":"time_request","client_time_ms":request.client_time_ms,
        "server_time_ms":response.server_time_ms}),
    )
}

pub(super) fn claim_reservation<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    c: protocol::ClaimReservation<'_>,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let bytes = ctx.decoded.bytes;
    let info = if let Some(claimed) = &active.claimed {
        if claimed.wire.as_slice() != bytes {
            plan.rejection = Some("claim_conflict");
        }
        claimed.game_info.clone()
    } else {
        // Local single-player loading policy, based on the installed
        // Domination/Unalaska definition. Objects follow on readiness.
        let profile = ctx.engine.match_profile();
        let scores = ctx.engine.round.scores.unwrap_or(profile.maximum_points);
        // The v1.0 GameInfo carries teams 0 and 1; a three-team world sends
        // team 2 in the trailer the 2.12 transcoder reads (see below).
        let (maximum_points, current_points) = if ctx.engine.wire_profile.three_teams() {
            (first_two(&profile.maximum_points)?, first_two(&scores)?)
        } else {
            (profile.maximum_points.two_teams()?, scores.two_teams()?)
        };
        let info = protocol::GameInfo {
            client_index: active.reservation.player,
            level_name: ctx.engine.map_name().to_owned(),
            start_time_ms: ctx.engine.world_epoch.unwrap_or(now).as_millis() as u32,
            attacking_faction: profile.attacking_faction,
            defending_faction: profile.defending_faction,
            maximum_points,
            current_points,
            game_type: profile.game_type,
        };
        plan.session.new_claim = Some(Claimed {
            wire: bytes.to_vec(),
            game_info: info.clone(),
            np_identity: c
                .np_identity
                .try_into()
                .map_err(|_| "invalid_np_identity_size")?,
        });
        info
    };
    if plan.rejection.is_none() {
        plan.outgoing =
            Some(info.encode_with_third_team(
                ctx.engine.wire_profile,
                game_info_third_team(ctx.engine)?,
            )?);
    }
    Ok(json!({"type":"claim_reservation",
        "np_bytes":c.np_identity.len(),"clan_bytes":c.clan.len(),"local_ip":c.local_ip,
        "public_key_bytes":c.public_key.len(),"private_key_bytes":c.private_key.len(),
        "symmetric_key_bytes":c.symmetric_key.len(),
        "map_announced":plan.rejection.is_none(),"start_time_ms":info.start_time_ms}))
}

/// Teams 0 and 1 of a three-team value, for the v1.0 part of its GameInfo.
fn first_two(values: &teams::PerTeam<i16>) -> Result<[i16; 2], &'static str> {
    match values.as_slice() {
        [first, second, ..] => Ok([*first, *second]),
        _ => Err("game_info_team_count_mismatch"),
    }
}

/// A three-team world's GameInfo trailer: team 2's faction and points.
/// `None` for a two-team world, whose GameInfo is the v1.0 one.
fn game_info_third_team<W: Write>(
    engine: &Engine<W>,
) -> Result<Option<protocol::GameInfoThirdTeam>, &'static str> {
    if !engine.wire_profile.three_teams() {
        return Ok(None);
    }
    let profile = engine.match_profile();
    let scores = engine.round.scores.unwrap_or(profile.maximum_points);
    let third = |values: &teams::PerTeam<i16>| {
        values
            .get(2)
            .copied()
            .ok_or("game_info_team_count_mismatch")
    };
    Ok(Some(protocol::GameInfoThirdTeam {
        faction: profile
            .faction_of(2)
            .ok_or("game_info_team_count_mismatch")?,
        maximum_points: third(&profile.maximum_points)?,
        current_points: third(&scores)?,
    }))
}

pub(super) fn client_ready<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::ClientReady,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    // A client is not ready while it loads the map and on its deploy screen,
    // never with a living or downed character. World effects count on that: on a
    // character that is not ready they fail the world tick. So such a report
    // changes nothing, and it protects nobody either.
    let ignored = !request.ready && active.life.damage_health().is_some();
    if let Some(claimed) = &active.claimed {
        plan.session.new_ready = Some(request.ready || ignored);
        if request.ready
            && let Some(ground) = &ctx.engine.ground_runtime
        {
            let changes = active
                .missed_ground_damage
                .iter()
                .map(|&index| (index, 1 << 18))
                .collect();
            plan.session.missed_ground_damage =
                ctx.engine.encode_ground_changes(ground, &changes, now)?;
        }
        // A client that has died since is sent the helicopters again, but older
        // changes of them may wait in its queue behind that list. So this has
        // the state as well.
        if request.ready
            && let Some(fleet) = ctx
                .engine
                .domination_gameplay
                .as_ref()
                .and_then(|world| world.state.helo.as_ref())
        {
            plan.session.missed_helo_damage = fleet
                .carriers
                .iter()
                .filter(|carrier| {
                    active
                        .missed_helo_damage
                        .contains(&carrier.source.object_index)
                })
                .map(|carrier| {
                    crate::domination_helo_damage::damage_delta(
                        carrier.source.object_index,
                        Some(carrier.damage.state),
                        Some(carrier.damage.wire),
                        now,
                        ctx.engine.wire_profile,
                    )
                })
                .collect::<Result<_, _>>()?;
        }
        if request.ready && active.initial_objects.is_none() {
            let character = &active.reservation.character;
            let team = active.team();
            if !ctx.engine.actor_matches_team(active) {
                return Err("character_faction_not_in_match");
            }
            // Membership comes from the participant's authored squad binding.
            // Native squad indices include the match-side offset.
            let squad_address = replication::SquadAddress::from_index_for_teams(
                ctx.engine.wire_profile.team_count(),
                active.squad_catalog.squad_index(),
            )?;
            if squad_address.team() != team {
                return Err("squad_side_mismatch");
            }
            let squads = ctx.engine.squad_creations(Some(active.reservation.player));
            let initial_inventory = character.replication_loadout(
                &ctx.engine.item_catalog,
                character
                    .replication_default_inventory_index(
                        &ctx.engine.item_catalog,
                        active.wire_profile,
                    )
                    .unwrap_or_else(|| character.initial_inventory_index()),
                active.wire_profile,
            );
            let snapshot = replication::PlayerAndSquad {
                sequence: 1,
                timestamp_ms: now.as_millis() as u32,
                player: replication::CharacterCreation {
                    object_index: active.reservation.player,
                    owner_index: active.reservation.player,
                    info: replication::CharacterInfo {
                        team,
                        faction: character.faction,
                        character_class: 21,
                        name: character.name.clone(),
                        client_index: active.reservation.player,
                        squad_index: squad_address.squad_index(),
                        account_id: active.reservation.account,
                        np_identity: claimed.np_identity,
                    },
                    mag_info: active.mag_info(
                        active
                            .reservation
                            .character
                            .progression
                            .unwrap_or_default()
                            .level,
                    ),
                    // The owner's client derives its own skill modifiers (for
                    // example the resuscitation gate) only from this creation.
                    // Opt-in: with it, lab clients lost their downed time.
                    skills: character.skills.filter(|_| ctx.engine.owner_skills_record),
                },
                squad: replication::SquadCreation {
                    object_index: squad_address.squad_index(),
                    owner_index: 0x105,
                    members: ctx.engine.squad_members(
                        squad_address.squad_index(),
                        Some(active.reservation.player),
                    ),
                    leader_index: ctx.engine.squad_leader_index(
                        squad_address.squad_index(),
                        &ctx.engine.squad_members(
                            squad_address.squad_index(),
                            Some(active.reservation.player),
                        ),
                    ),
                },
            }
            .encode_with_match_state_inventory_and_squads_with_profile(
                &replication::MatchStateCreation {
                    object_index: 0,
                    owner_index: 0x105,
                    phase: if let Some(outcome) = &ctx.engine.round.outcome {
                        if outcome.finalized {
                            replication::MatchPhase::PostGame
                        } else {
                            replication::MatchPhase::EndCountdown
                        }
                    } else if ctx.engine.match_started
                        || ctx.engine.quorum_satisfied(now, Some(active))
                    {
                        replication::MatchPhase::Playing
                    } else {
                        replication::MatchPhase::PreGame
                    },
                },
                initial_inventory.as_ref(),
                &squads,
                ctx.engine.wire_profile,
            )?;
            plan.session.new_inventory_handle = initial_inventory.as_ref().map(|l| l.handle);
            plan.session.new_spawned_loadout = initial_inventory.clone();
            plan.outgoing = Some(snapshot.clone());
            plan.replication.initial_objects = Some(snapshot);
        }
    }
    let mut decoded = json!({"type":"client_ready","ready":request.ready,
        "map_announced":active.claimed.is_some(),
        "initial_player_squad":plan.replication.initial_objects.is_some(),
        "initial_match_state":plan.replication.initial_objects.is_some()});
    if ignored {
        decoded["ignored"] = json!("character_has_a_life");
    }
    Ok(decoded)
}

pub(super) fn enter_game<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    // The initial snapshot includes Playing state and a character.
    // Native EnterGame marks entry; it has no direct spawn or ack.
    plan.session.entered_game = active.may_enter_game();
    Ok(
        json!({"type":"enter_game","accepted":plan.session.entered_game,
        "already_entered":active.entered_game,
        "desired_inventory_index":active.selected_loadout.map(|s| s.desired_inventory_index())}),
    )
}

pub(super) fn select_loadout<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::SelectLoadout,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let accepted = active.claimed.is_some() && active.initial_objects.is_some();
    if accepted {
        plan.session.selected_loadout = Some(request);
        match ctx.engine.plan_loadout_selection(active, request) {
            Ok(receipt) => plan.session.loadout_selection = receipt,
            Err(code) => plan.gameplay_denial = Some(code),
        }
    }
    // This stores a desired slot, not equipped inventory. Native
    // inventory validity and application belong to respawn.
    Ok(
        json!({"type":"select_loadout","index":request.index,"accepted":accepted,
        "desired_inventory_index":request.desired_inventory_index(),
        "loadout_selection":plan.session.loadout_selection.as_ref()}),
    )
}

pub(super) fn squad_spawn_selection<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::SquadSpawnSelection,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    let squad = active.squad_catalog.squad_index();
    let leader = if ctx.engine.native_leader_election() {
        ctx.engine.held_squad_order_leader(active)
    } else {
        ctx.engine.squad_members(squad, None)[0] == active.reservation.player
    };
    let accepted = ctx.accepted_client_route
        && active.entered_game
        && active.ready_for_updates
        && active.initial_objects.is_some()
        && active
            .squad_catalog
            .alpha(request.spawn_point_index)
            .is_some()
        && leader
        && history_available;
    if accepted && request.spawn_point_index != active.squad_spawn {
        let follows = active
            .selected_spawn
            .is_none_or(|s| s.spawn_point_index == active.squad_spawn);
        let packet = replication::SquadSpawnAssignment {
            sequence: next_sequence,
            timestamp_ms: now.as_millis() as u32,
            spawn_point_index: request.spawn_point_index,
        }
        .encode_with_character_for_player_and_catalog_with_profile(
            follows,
            active.reservation.player,
            active.squad_catalog.as_ref(),
            ctx.engine.wire_profile,
        )?;
        plan.outgoing = Some(packet.clone());
        plan.replication.squad_spawn_delta = Some(packet);
        plan.session.squad_spawn = Some(request.spawn_point_index);
        // Native SetSpawnPointID changes members following the old
        // squad point, preserving their individual overrides.
        if follows {
            plan.session.selected_spawn = Some(protocol::CharacterSpawnSelection {
                spawn_point_index: request.spawn_point_index,
            });
        }
    }
    if !accepted {
        plan.gameplay_denial = Some("squad_spawn_unavailable");
    }
    Ok(
        json!({"type":"squad_spawn_selection","spawn_point_index":request.spawn_point_index,
        "alt_insertion_index":request.alt_insertion_index,"accepted":accepted,
        "previous_spawn_point_index":active.squad_spawn}),
    )
}

pub(super) fn character_spawn_selection<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::CharacterSpawnSelection,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    // The choice is stored for the next life, so a player may change it at
    // any time: alive, downed or dead. It applies when a life next starts.
    let accepted = active.entered_game
        && active.ready_for_updates
        && history_available
        && active
            .squad_catalog
            .as_ref()
            .alpha(request.spawn_point_index)
            .is_some();
    if accepted {
        plan.session.selected_spawn = Some(request);
        if request.spawn_point_index
            != active
                .selected_spawn
                .map_or(active.squad_spawn, |s| s.spawn_point_index)
        {
            let packet = replication::CharacterSpawnAssignment {
                sequence: next_sequence,
                timestamp_ms: now.as_millis() as u32,
                spawn_point_index: request.spawn_point_index,
            }
            .encode_for_player_with_catalog_with_profile(
                active.reservation.player,
                active.squad_catalog.as_ref(),
                ctx.engine.wire_profile,
            )?;
            plan.outgoing = Some(packet.clone());
            plan.replication.squad_spawn_delta = Some(packet);
        }
    } else {
        plan.gameplay_denial = Some("character_spawn_unavailable");
    }
    Ok(
        json!({"type":"spawn_selection","spawn_point_index":request.spawn_point_index,"accepted":accepted}),
    )
}

pub(super) fn cancel_respawn<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    // Native connection handler always returns 0x0214; an existing
    // unspawned character can leave the queue idempotently. Neither
    // readiness nor an expired deadline means it already spawned.
    let accepted = active.initial_objects.is_some() && active.life.next_generation().is_some();
    plan.session.cancel_pending_spawn = accepted;
    plan.outgoing = Some(protocol::CancelRespawnResult { success: accepted }.encode());
    Ok(json!({"type":"cancel_respawn","accepted":accepted,
        "was_queued":active.pending_spawn_deadline.is_some(),
        "alive":active.life.is_alive(),"ready":active.ready_for_updates}))
}

/// The team's running wave clock, or the one its first queued character
/// starts: the first wave after the authored initial delay, then every
/// (strategics-adjusted) period.
pub(super) fn team_wave_clock<W: Write>(
    engine: &Engine<W>,
    team: u8,
    now: Duration,
) -> Result<TeamWaveClock, &'static str> {
    if let Some(clock) = engine.team_waves[usize::from(team)] {
        return Ok(clock);
    }
    let policy = engine.match_profile();
    let period = Duration::from_millis(u64::from(
        engine.strategic_spawn_interval(team, policy.spawn_wave_ms[usize::from(team)])?,
    ));
    Ok(TeamWaveClock::starting(
        now.checked_add(Duration::from_millis(u64::from(
            policy.initial_spawn_delay_ms[usize::from(team)],
        )))
        .ok_or("wave_clock_overflow")?,
        period,
    ))
}

pub(super) fn confirm_respawn<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    // Retail SimCharacter::RecvMessageConfirmRespawn clears the incapacitated
    // condition of a downed character before its dead check, so the
    // confirmation gives up the downed life and then joins the queue.
    let gave_up = super::combat::plan_downed_give_up(ctx, plan)?;
    let life = plan.combat.new_life.unwrap_or(active.life);
    let eligible = active.entered_game
        && active.ready_for_updates
        && active
            .squad_catalog
            .as_ref()
            .alpha(
                active
                    .selected_spawn
                    .map_or(active.squad_spawn, |s| s.spawn_point_index),
            )
            .is_some()
        && active.emplacement_creation.is_some()
        && ctx.engine.actor_matches_team(active)
        && life.next_generation().is_some();
    // A confirmation takes the team's next wave, as in retail, even when the
    // character already rejoined the queue by itself for a later one: its
    // respawn screen is open, so the respawn queue's cutoff no longer applies.
    let earlier_wave = match (
        active.pending_spawn_deadline,
        ctx.engine.team_waves[usize::from(active.team())],
    ) {
        (Some(pending), Some(clock)) => Some(clock.next_after(now)?).filter(|next| *next < pending),
        _ => None,
    };
    if eligible && (active.pending_spawn_deadline.is_none() || earlier_wave.is_some()) {
        // Reserve room for both the deadline and its physical spawn.
        if ctx.engine.maximum_players == 1
            && active.replication_history.len() + 2 > MAX_REPLICATION_HISTORY
        {
            plan.gameplay_denial = Some("replication_history_limit");
        } else {
            let team = active.team();
            let clock = team_wave_clock(ctx.engine, team, now)?;
            let deadline = clock.next_after(now)?;
            if gave_up.is_some() {
                // The direct reply already carries the death. Queue now; the
                // owner's next update or the world tick publishes the deadline.
                plan.session.new_spawn_deadline = Some(deadline);
                plan.session.new_team_wave = Some(clock);
            } else {
                let packet = replication::TeamSpawnDeadline {
                    sequence: next_sequence,
                    timestamp_ms: now.as_millis() as u32,
                    object_index: 0,
                    team,
                    deadline_ms: deadline.as_millis() as u32,
                }
                .encode_with_profile(ctx.engine.wire_profile)?;
                plan.outgoing = Some(packet.clone());
                plan.replication.wave_delta = Some(packet);
                plan.session.new_spawn_deadline = Some(deadline);
                plan.session.published_wave_deadline = Some(deadline);
                plan.session.new_team_wave = Some(clock);
            }
        }
    }
    Ok(
        json!({"type":"confirm_respawn","eligible":eligible,"spawn_sent":false,
        "downed_give_up_generation":gave_up,
        "already_spawned":active.life.is_alive(),
        "queued":plan.session.new_spawn_deadline.or(active.pending_spawn_deadline).is_some(),
        "moved_to_earlier_wave":earlier_wave.is_some() && plan.session.new_spawn_deadline.is_some(),
        "deadline_ms":plan.session.new_spawn_deadline.or(active.pending_spawn_deadline).map(|d|d.as_millis() as u32),
        "replication_sequence":if plan.replication.wave_delta.is_some() || plan.replication.damage_delta.is_some(){Some(next_sequence)}else{None},
        "spawn_point_index":active.selected_spawn.map_or(active.squad_spawn,|s|s.spawn_point_index),
        "policy":"authored_match_side_spawn_wave"}),
    )
}

pub(super) fn ping_request<W: Write>(
    _ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::PingRequest,
) -> Result<Value, &'static str> {
    plan.outgoing = Some(
        protocol::PingResponse {
            client_time_ms: request.client_time_ms,
        }
        .encode(),
    );
    Ok(json!({"type":"ping_request","client_time_ms":request.client_time_ms}))
}

/// Retail `MagSimCharacter::HandleChangeNominations` (0x0093d0c0): an unchanged
/// value is ignored; otherwise SetNominations masks it and, in game, removes a
/// leader whose bit cleared or promotes into a vacancy. No reply is sent.
pub(super) fn change_player_nominations<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::ChangePlayerNominations,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let masked = ctx
        .engine
        .requested_nominations(active, request.nominations)
        .filter(|_| active.initial_objects.is_some());
    let changed = masked.filter(|n| *n != active.nominations);
    plan.session.new_nominations = changed;
    Ok(
        json!({"type":"change_player_nominations","requested":request.nominations,
        "masked":masked,"previous":active.nominations,"changed":changed.is_some(),
        "supported":masked.is_some()}),
    )
}

pub(super) fn change_player_squad<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::ChangePlayerSquad,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let current = active.squad_catalog.squad_index();
    let target = u16::from(request.squad_index);
    let count = ctx.engine.squad_reservation_count(target);
    let candidate = active
        .squad_catalog
        .for_squad(target)
        .ok()
        .and_then(|mut catalog| {
            let inherited = ctx.engine.squad_spawn_for(target)?;
            catalog.set_runtime_default(inherited).ok()?;
            Some(catalog)
        });
    // The bunker restriction predates indexed hospitals. With indexed
    // hospitals (Domination, or Acquisition with bound field hospitals) each
    // squad's hospital point seats its own lives, so a squad change keeps the
    // original server's rule: another squad in the same platoon with room.
    let bunker_supported = candidate.as_ref().is_some_and(|c| {
        !c.match_profile().has_bunkers
            || ctx.engine.indexed_hospital_seats()
            || target == ctx.engine.spawn_catalog.as_ref().unwrap().squad_index()
    });
    let accepted = active.initial_objects.is_some()
        && active.ready_for_updates
        && current != target
        && current & !3 == target & !3
        && count < ctx.engine.match_profile().squad_capacity
        && candidate.is_some()
        && bunker_supported
        && !active.replication_backlogged;
    if accepted {
        plan.session.squad_catalog = candidate.map(std::sync::Arc::new);
    }
    plan.outgoing = Some(protocol::ChangePlayerSquadResult { success: accepted }.encode());
    Ok(
        json!({"type":"change_player_squad","previous_squad_index":current,
        "squad_index":target,"accepted":accepted,"target_member_count":count,
        "bunker_vehicle_support":bunker_supported}),
    )
}
