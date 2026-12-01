using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using Server.Medius;

// Three-faction (Escalation) match profiles: invented profile identities, queue tickets and worker
// replies only. The golden rows are the Rust worker's own synthetic test output
// (gameplay/src/match_profiles.rs), so both sides of the contract stay byte-identical.
internal static class ThreeFactionChecks
{
    static void Check(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
    }
    static void Throws<T>(Action action, string message) where T : Exception
    {
        try { action(); }
        catch (T) { return; }
        throw new Exception(message);
    }

    const string Formation = "formation-escalation";
    // Rust's three_faction_profile_rows_replace_the_pair_and_advertise_the_capability: team slots are the
    // level's, factions the match's choice per slot.
    const string EscalationRow = "{\"profile_id\":\"escalation-synthetic\",\"game_type\":4,\"factions\":[1,0,2],\"owner_faction\":0," +
        "\"maximum_players\":96,\"team_capacity\":32,\"human_capacity\":32,\"human_team_capacity\":16}";
    const string EscalationSelection = "{\"formation_id\":\"formation-escalation\",\"profile_id\":\"escalation-synthetic\",\"game_type\":4," +
        "\"factions\":[1,0,2],\"owner_faction\":0}";
    // Rust's golden_two_team_bridge_output_is_unchanged.
    static readonly string[] TwoFactionRows =
    {
        "{\"profile_id\":\"party-profile\",\"game_type\":0,\"attacking_faction\":0,\"defending_faction\":1,\"maximum_players\":8,\"team_capacity\":4,\"squad_capacity\":2,\"squad_counts\":[2,2]}",
        "{\"profile_id\":\"p-1-2-0\",\"game_type\":1,\"attacking_faction\":2,\"defending_faction\":0,\"maximum_players\":2,\"team_capacity\":1}",
        "{\"profile_id\":\"sabotage\",\"game_type\":0,\"attacking_faction\":0,\"defending_faction\":1,\"maximum_players\":2,\"team_capacity\":1}",
    };
    const string TwoFactionSelection = "{\"formation_id\":\"formation-golden\",\"profile_id\":\"p-1-2-0\",\"game_type\":1,\"attacking_faction\":2,\"defending_faction\":0}";

    static readonly string[] AllCapabilities = { "match_profiles_v1", "world_capacity_v1", GameplayMatchProfileCodec.ThreeFactionCapability };

    static byte[] Hello(string rows, params string[] capabilities) => System.Text.Encoding.UTF8.GetBytes(
        "{\"v\":2,\"request_id\":\"synthetic\",\"ok\":true,\"error\":null,\"messages\":[],\"capabilities\":" +
        JsonSerializer.Serialize(capabilities) + ",\"match_profiles\":[" + rows + "]}");
    static byte[] Selected(string selection) => System.Text.Encoding.UTF8.GetBytes(
        "{\"v\":2,\"request_id\":\"synthetic\",\"ok\":true,\"error\":null,\"messages\":[],\"match_profiles\":[],\"selected_match\":" + selection + "}");
    static IReadOnlyList<MagMatchProfile> Rows(string rows, params string[] capabilities) =>
        GameplayBridgeResponseCodec.TryParse(Hello(rows, capabilities), "synthetic", true, out var hello) ? hello.MatchProfiles : null;

    /// <summary>Rows and selections decode and encode in either form; three factions only with the capability.</summary>
    public static void Codec()
    {
        var rows = Rows(EscalationRow, AllCapabilities);
        Check(rows?.Count == 1, "Rust's three-faction row was refused");
        var row = rows[0];
        Check(row.ThreeFaction && row.GameType == 4 && row.Factions.SequenceEqual(new byte[] { 1, 0, 2 }) && row.OwnerFaction == 0 &&
            row.TeamCount == 3 && row.TeamFactions.SequenceEqual(new byte[] { 1, 0, 2 }) &&
            row.AttackingFaction == MagMatchProfile.NoFaction && row.DefendingFaction == MagMatchProfile.NoFaction &&
            row.MaximumPlayers == 96 && row.TeamCapacity == 32 && row.HumanCapacity == 32 && row.HumanTeamCapacity == 16 && row.LargeWorld,
            "Three-faction row fields lost");
        // Team = level slot; the faction of each slot is the row's choice.
        Check(row.TeamOf(1) == 0 && row.TeamOf(0) == 1 && row.TeamOf(2) == 2 && row.TeamOf(3) == -1 &&
            new byte[] { 0, 1, 2 }.All(row.Serves), "Factions not mapped to their slots");
        Check(GameplayMatchProfileCodec.Encode(row) == EscalationRow, "Three-faction row did not encode as the worker writes it");

        // Every order of 0..2 is a valid slot assignment.
        foreach (var order in new[] { new[] { 0, 1, 2 }, new[] { 0, 2, 1 }, new[] { 1, 2, 0 }, new[] { 2, 1, 0 }, new[] { 2, 0, 1 } })
        {
            string text = EscalationRow.Replace("[1,0,2]", "[" + string.Join(",", order) + "]");
            var parsed = Rows(text, AllCapabilities);
            Check(parsed?[0].Factions.Select(f => (int)f).SequenceEqual(order) == true && GameplayMatchProfileCodec.Encode(parsed[0]) == text,
                "Faction order " + string.Join(",", order) + " not accepted as given");
        }
        // Squads per team, and a small world without human caps.
        string squads = "{\"profile_id\":\"escalation-small\",\"game_type\":4,\"factions\":[2,0,1],\"owner_faction\":1," +
            "\"maximum_players\":24,\"team_capacity\":8,\"squad_capacity\":8,\"squad_counts\":[1,1,1],\"bot_fill_total\":24}";
        var small = Rows(squads, AllCapabilities)?[0];
        Check(small != null && small.SquadCounts.SequenceEqual(new[] { 1, 1, 1 }) && small.BotFillTotal == 24 && !small.LargeWorld &&
            small.HumanCapacity == 24 && small.HumanTeamCapacity == 8 && GameplayMatchProfileCodec.Encode(small) == squads,
            "Three-faction squads, bot fill or small capacity lost");

        // Without the capability, or malformed, the hello is refused (startup fails, never mid-match).
        Check(Rows(EscalationRow, "match_profiles_v1", "world_capacity_v1") == null, "Three-faction row accepted without its capability");
        foreach (var (bad, why) in new[]
        {
            (EscalationRow.Replace("\"owner_faction\":0,", "\"owner_faction\":0,\"attacking_faction\":1,\"defending_faction\":0,"), "both forms"),
            (EscalationRow.Replace("\"owner_faction\":0,", ""), "no owner"),
            (EscalationRow.Replace("\"factions\":[1,0,2],", ""), "owner without factions"),
            (EscalationRow.Replace("[1,0,2]", "[0,1,1]"), "a repeated faction"),
            (EscalationRow.Replace("[1,0,2]", "[0,1]"), "two factions"),
            (EscalationRow.Replace("[1,0,2]", "[0,1,2,0]"), "four factions"),
            (EscalationRow.Replace("[1,0,2]", "[0,1,3]"), "faction 3"),
            (EscalationRow.Replace("\"owner_faction\":0", "\"owner_faction\":3"), "owner 3"),
            (EscalationRow.Replace("\"game_type\":4", "\"game_type\":0"), "another mode"),
            (EscalationRow.Replace("\"maximum_players\":96", "\"maximum_players\":97"), "more than three teams hold"),
            (EscalationRow.Replace("\"human_capacity\":32", "\"human_capacity\":33"), "too many humans"),
            (squads.Replace("[1,1,1]", "[1,1]"), "two squad counts"),
            (TwoFactionRows[2].Replace("\"game_type\":0", "\"game_type\":4"), "a pair for Escalation"),
        })
            Check(Rows(bad, AllCapabilities) == null, "Accepted a three-faction row with " + why);

        // Two-faction rows decode the same with or without the capability and encode as they always did.
        foreach (string pair in TwoFactionRows)
        {
            var plain = Rows(pair, "match_profiles_v1")?.Single();
            var capable = Rows(pair, AllCapabilities)?.Single();
            Check(plain != null && !plain.ThreeFaction && plain.TeamCount == 2 && plain.Factions == null && plain.OwnerFaction == null &&
                (plain with { SquadCounts = null }) == (capable with { SquadCounts = null }) &&
                plain.SquadCounts?.SequenceEqual(capable.SquadCounts) != false && plain.TeamFactions.SequenceEqual(new[] { plain.AttackingFaction, plain.DefendingFaction }) &&
                GameplayMatchProfileCodec.Encode(plain) == pair, "Two-faction row changed: " + pair);
        }
        // Both kinds in one hello.
        Check(Rows(TwoFactionRows[2] + "," + EscalationRow, AllCapabilities)?.Count(p => p.ThreeFaction) == 1, "Mixed hello refused");

        // Selections: the pair as before; the three factions match only the row they name.
        Check(GameplayBridgeResponseCodec.TryParse(Selected(TwoFactionSelection), "synthetic", false, out var pairAck) &&
            GameplayMatchProfileCodec.Encode(pairAck.SelectedMatch) == TwoFactionSelection && pairAck.SelectedMatch.Factions == null,
            "Two-faction selection changed");
        Check(GameplayBridgeResponseCodec.TryParse(Selected(EscalationSelection), "synthetic", false, out var ack), "Three-faction selection refused");
        var selected = ack.SelectedMatch;
        Check(selected.GameType == 4 && selected.Factions.SequenceEqual(new byte[] { 1, 0, 2 }) && selected.OwnerFaction == 0 &&
            GameplayMatchProfileCodec.Encode(selected) == EscalationSelection, "Three-faction selection fields lost");
        Check(LocalDmeHost.MatchesFormationAcknowledgement(ack, Formation, row), "Exact three-faction ack refused");
        var reordered = MagMatchProfile.ThreeFactions(row.ProfileId, new byte[] { 0, 1, 2 }, 0, 96, 32, advertisedHumanCapacity: 32, advertisedHumanTeamCapacity: 16);
        Check(!LocalDmeHost.MatchesFormationAcknowledgement(ack, Formation, reordered), "Ack with other slot factions accepted");
        Check(!LocalDmeHost.MatchesFormationAcknowledgement(ack, Formation, row with { OwnerFaction = 1 }), "Ack with another owner accepted");
        Check(!LocalDmeHost.MatchesFormationAcknowledgement(ack, Formation,
            new MagMatchProfile(row.ProfileId, 4, MagMatchProfile.NoFaction, MagMatchProfile.NoFaction, 96, 32)), "Three-faction ack matched a row without factions");
        Check(!LocalDmeHost.MatchesFormationAcknowledgement(pairAck, "formation-golden",
            MagMatchProfile.ThreeFactions("p-1-2-0", new byte[] { 2, 0, 1 }, 0, 3, 1)), "Pair ack matched a three-faction row");
        foreach (string bad in new[] { EscalationSelection.Replace(",\"owner_faction\":0", ""),
            EscalationSelection.Replace("\"game_type\":4", "\"game_type\":1"), EscalationSelection.Replace("[1,0,2]", "[1,1,2]"),
            EscalationSelection.Replace("}", ",\"attacking_faction\":1}") })
            Check(!GameplayBridgeResponseCodec.TryParse(Selected(bad), "synthetic", false, out _), "Malformed three-faction selection accepted: " + bad);
        var withEpoch = EscalationSelection.Replace("}", ",\"admission_epoch\":7}");
        Check(GameplayBridgeResponseCodec.TryParse(Selected(withEpoch), "synthetic", false, out var epochAck) &&
            epochAck.SelectedMatch.AdmissionEpoch == 7 && GameplayMatchProfileCodec.Encode(epochAck.SelectedMatch) == withEpoch, "Selection epoch lost");
    }

    /// <summary>A three-team match ends in team_{n}_victory; the two-team reasons are unchanged.</summary>
    public static void TerminalReasons()
    {
        static bool Parses(string reason) => GameplayBridgeResponseCodec.TryParse(System.Text.Encoding.UTF8.GetBytes(
            "{\"v\":2,\"request_id\":\"synthetic\",\"ok\":true,\"error\":null,\"messages\":[],\"match_terminal\":{\"world_id\":7," +
            "\"match_id\":\"synthetic-match-0001\",\"reason\":\"" + reason + "\",\"reservation_ids\":[\"synthetic-reservation-01\"]}}"),
            "synthetic", true, out var reply) && reply.MatchTerminal?.Reason == reason;
        foreach (string reason in new[] { "attacker_victory", "defender_victory", "team_0_victory", "team_1_victory", "team_2_victory" })
            Check(Parses(reason), reason + " refused");
        foreach (string reason in new[] { "team_3_victory", "team__victory", "team_victory", "draw", "Team_0_victory" })
            Check(!Parses(reason), reason + " accepted");
    }

    static MagQueuedHuman Human(string id, byte faction, long order, int mode = MagMatchProfile.EscalationGameType) => new(id, mode, faction, order);
    static MagMatchProfile Map(string id, byte[] factions, int team = 8, int? bots = null) =>
        MagMatchProfile.ThreeFactions(id, factions, factions[0], team * 3, team, botFillTotal: bots);

    /// <summary>No opponent draw and no orientation: every faction is eligible on its own slot, per-faction
    /// minima hold, the map is drawn at random, and two-faction selection is untouched.</summary>
    public static void Matchmaking()
    {
        var maps = new[] { Map("escalation-a", new byte[] { 1, 0, 2 }), Map("escalation-b", new byte[] { 2, 1, 0 }) };
        var pairsOnly = new MagMatchProfile("sabotage-1-0", 0, 1, 0, 64, 32);
        var queue = new[] { Human("valor", 0, 0), Human("sver", 2, 1), Human("raven", 1, 2), Human("valor-2", 0, 3) };
        foreach (int draw in new[] { 0, 1 })
        {
            var bounds = new List<int>();
            var selection = MagFactionMatchmaking.Select(queue, maps, 3, 24, new[] { 1, 1, 1 }, n => { bounds.Add(n); return draw; });
            Check(selection?.Profile == maps[draw] && bounds.SequenceEqual(new[] { 2 }), "Map not drawn once among the feasible maps");
            Check(selection.Players.Select(p => p.TicketId).SequenceEqual(new[] { "valor", "sver", "raven", "valor-2" }),
                "Every faction was not eligible, in queue order");
        }
        // Without bot fill a formation needs a human on every team, whatever the operator's minima.
        Check(MagFactionMatchmaking.FormationMinimum(maps[0], 1) == 3 && MagFactionMatchmaking.FormationMinima(maps[0], new[] { 0, 0, 0 }).SequenceEqual(new[] { 1, 1, 1 }),
            "Three-faction formation floor not one per team");
        var twoFactions = new[] { Human("valor", 0, 0), Human("sver", 2, 1) };
        Check(MagFactionMatchmaking.Select(twoFactions, maps, 3, 24, MagFactionMatchmaking.FormationMinima(maps[0], new[] { 0, 0, 0 }), n => 0) == null,
            "Formed without a human on every team");
        // The operator names minima per faction (0 Valor, 1 Raven, 2 S.V.E.R.); each map takes them in its own
        // slot order. Bot-filled maps take them unfloored: the live lab's 1,0,1 is Valor and S.V.E.R.
        var filled = maps.Select(map => map with { BotFillTotal = 24 }).ToArray();
        Check(MagFactionMatchmaking.TeamMinima(filled[0], new[] { 1, 0, 1 }).SequenceEqual(new[] { 0, 1, 1 }) &&
            MagFactionMatchmaking.TeamMinima(filled[1], new[] { 1, 0, 1 }).SequenceEqual(new[] { 1, 0, 1 }) &&
            MagFactionMatchmaking.TeamMinima(filled[1], new[] { 3, 2, 1 }).SequenceEqual(new[] { 1, 2, 3 }) &&
            MagFactionMatchmaking.TeamMinima(null, new[] { 3, 2, 1 }).SequenceEqual(new[] { 3, 2, 1 }) &&
            MagFactionMatchmaking.TeamMinima(pairsOnly, new[] { 2, 1 }).SequenceEqual(new[] { 2, 1 }), "Per-faction minima not put in slot order");
        Check(MagFactionMatchmaking.FormationMinima(filled[0], new[] { 1, 0, 1 }).SequenceEqual(new[] { 0, 1, 1 }) &&
            MagFactionMatchmaking.FormationMinimum(filled[0], 1) == 1, "Bot-filled minima were floored");
        foreach (var map in filled)
        {
            var lab = MagFactionMatchmaking.Select(twoFactions, new[] { map }, 1, 24, new[] { 1, 0, 1 }, n => 0);
            Check(lab?.Players.Count == 2, "Valor and S.V.E.R. did not start " + map.ProfileId + " under 1,0,1");
            Check(MagFactionMatchmaking.Select(twoFactions, new[] { map }, 1, 24, new[] { 0, 1, 0 }, n => 0) == null,
                "Raven's minimum ignored on " + map.ProfileId);
        }
        // ForProfile takes minima already in slot order: slot 0 of escalation-a is Raven.
        Check(MagFactionMatchmaking.ForProfile(twoFactions, filled[0], 2, 24, new[] { 0, 1, 1 })?.Players.Count == 2,
            "Valor and S.V.E.R. did not fill slots 1 and 2 of escalation-a");
        Check(MagFactionMatchmaking.ForProfile(twoFactions, filled[0], 2, 24, new[] { 1, 0, 1 }) == null, "Raven's slot minimum ignored");
        var solo = MagFactionMatchmaking.Select(new[] { Human("solo", 1, 0) }, filled, 1, 24, new[] { 0, 0, 0 }, n => 1);
        Check(solo?.Profile == filled[1] && solo.Players.Single().TicketId == "solo", "One human did not start a bot-filled Escalation map");
        Check(MagFactionMatchmaking.Select(queue, filled, 1, 24, new[] { 0, 0 }, n => 0) == null, "Two minima formed a three-team world");

        // Per-faction human caps and the world cap bound the cohort; the oldest still go first.
        var crowded = Enumerable.Range(0, 6).Select(i => Human("valor-" + i, 0, i)).Concat(new[] { Human("raven", 1, 10), Human("sver", 2, 11) }).ToArray();
        var capped = MagFactionMatchmaking.ForProfile(crowded, Map("escalation-small", new byte[] { 0, 1, 2 }, team: 4), 3, 64, new[] { 1, 1, 1 });
        Check(capped?.Players.Count(p => p.Faction == 0) == 4 && capped.Players.Count == 6, "Per-faction cap not applied");
        var worldCapped = MagFactionMatchmaking.ForProfile(crowded, Map("escalation-small", new byte[] { 0, 1, 2 }, team: 4), 3, 5, new[] { 1, 1, 1 });
        Check(worldCapped?.Players.Select(p => p.TicketId).OrderBy(id => id).SequenceEqual(new[] { "raven", "sver", "valor-0", "valor-1", "valor-2" }) == true,
            "Minima not reserved before the oldest filled the world");
        // Late join: any faction, one human, up to its slot's cap.
        foreach (byte faction in new byte[] { 0, 1, 2 })
            Check(MagFactionMatchmaking.ForProfile(new[] { Human("late", faction, 0) }, maps[0], 1, 24, new[] { 0, 0, 0 })?.Players.Count == 1,
                "Late join refused for faction " + faction);
        // Other modes' tickets never enter, and parties are refused visibly (they reach only registry worlds).
        Check(MagFactionMatchmaking.ForProfile(new[] { Human("sabotage", 0, 0, 0) }, maps[0], 1, 24, new[] { 0, 0, 0 }) == null, "Sabotage ticket entered Escalation");
        Throws<InvalidOperationException>(() => MagFactionMatchmaking.ForProfile(new[] { new MagQueuedHuman("party", 4, 0, 0, 2) },
            maps[0] with { SquadCapacity = 8, SquadCounts = new[] { 1, 1, 1 } }, 1, 24, new[] { 0, 0, 0 }), "Three-faction party placed");

        // Two-faction matchmaking is unchanged beside Escalation rows: the same opponent and role draws.
        var pairs = (from attacker in new byte[] { 0, 1, 2 } from defender in new byte[] { 0, 1, 2 } where attacker != defender
                     select new MagMatchProfile($"sabotage-{attacker}-{defender}", 0, attacker, defender, 64, 32)).ToArray();
        var sabotage = new[] { Human("old", 1, 0, 0), Human("zero", 0, 1, 0), Human("two", 2, 2, 0), Human("escalation", 0, -1) };
        var pairBounds = new List<int>();
        var draws = new Queue<int>(new[] { 1, 0 });
        var pair = MagFactionMatchmaking.Select(sabotage.Take(3).ToArray(), pairs.Concat(maps).ToArray(), 2, 64, new[] { 1, 1 },
            n => { pairBounds.Add(n); return draws.Dequeue(); });
        Check(pair?.Profile.AttackingFaction == 1 && pair.Profile.DefendingFaction == 2 && pairBounds.SequenceEqual(new[] { 2, 2 }),
            "Two-faction draws changed beside three-faction rows");

        // Profiles: Escalation only, three distinct factions, an owner, no pair; pairs keep modes 0..2.
        foreach (var (bad, why) in new (MagMatchProfile, string)[]
        {
            (maps[0] with { GameType = 0 }, "another mode"),
            (maps[0] with { Factions = new byte[] { 0, 0, 1 } }, "a repeated faction"),
            (maps[0] with { OwnerFaction = null }, "no owner"),
            (maps[0] with { AttackingFaction = 0 }, "a pair as well"),
            (maps[0] with { SquadCounts = new[] { 1, 1 } }, "two squad counts"),
            (new MagMatchProfile("pair-escalation", 4, 0, 1, 64, 32), "a pair for Escalation"),
            (new MagMatchProfile("pair-owner", 0, 0, 1, 64, 32) { OwnerFaction = 0 }, "an owner on a pair"),
        })
            Throws<ArgumentException>(() => MagFactionMatchmaking.ForProfile(Array.Empty<MagQueuedHuman>(), bad, 1, 24, new[] { 0, 0, 0 }),
                "Profile with " + why + " accepted");
        Throws<ArgumentException>(() => MagFactionMatchmaking.ForProfile(queue, maps[0], 1, 24, new[] { 0, 0, 0, 0 }), "Four minima accepted");
        Throws<ArgumentException>(() => MagFactionMatchmaking.ForProfile(new[] { Human("suppression", 0, 0, 3) }, maps[0], 1, 24, new[] { 0, 0, 0 }),
            "A Suppression ticket entered faction matchmaking");
        Check(MagWorldCapacity.ValidHumanCaps(96, 32, 32, 16, 3) && !MagWorldCapacity.ValidHumanCaps(96, 32, 32, 10, 2) &&
            MagWorldCapacity.ValidHumanCaps(96, 32, 30, 10, 3), "Human caps not scaled by the team count");
    }

    /// <summary>configure_match names one minimum per team; the two-team request is unchanged. The
    /// registry (v1.0 protocol) keeps two.</summary>
    public static void Configure()
    {
        var three = new MagMatchStartupPolicy(1, 32, new[] { 1, 0, 1 });
        Check(three.MinimumPlayers == 2 && three.TeamCount == 3 && three.MinimumPerTeam.SequenceEqual(new[] { 1, 0, 1 }), "Three minima lost");
        Check(JsonSerializer.Serialize(three.ConfigureRequest("synthetic", 20231, 1793)) ==
            "{\"v\":2,\"request_id\":\"synthetic\",\"op\":\"configure_match\",\"application_id\":20231,\"minimum_players\":2,\"maximum_players\":32," +
            "\"minimum_players_per_team\":[1,0,1],\"protocol\":1793}", "Three-team configure_match changed");
        Check(JsonSerializer.Serialize(three.WithProfileMaximum(24).ConfigureRequest("synthetic", 20231, 1793)).Contains("\"maximum_players\":24,\"minimum_players_per_team\":[1,0,1]"),
            "Profile maximum dropped the third minimum");
        var two = new MagMatchStartupPolicy(2, 8, new[] { 1, 1 });
        Check(JsonSerializer.Serialize(two.ConfigureRequest("synthetic", 20231)) ==
            "{\"v\":2,\"request_id\":\"synthetic\",\"op\":\"configure_match\",\"application_id\":20231,\"minimum_players\":2,\"maximum_players\":8,\"minimum_players_per_team\":[1,1]}" &&
            two.TeamCount == 2 && new MagMatchStartupPolicy(1, 8, null).MinimumPerTeam.SequenceEqual(new[] { 0, 0 }), "Two-team configure_match changed");
        foreach (var minima in new[] { new[] { 1 }, new[] { 0, 0, 0, 0 }, new[] { 1, -1, 1 }, new[] { 20, 20, 20 } })
            Throws<ArgumentException>(() => new MagMatchStartupPolicy(1, 32, minima), "Minima accepted: " + string.Join(",", minima));

        static string Registry(string minima) => "{\"format\":\"mag_world_registry_v1\",\"application_id\":20231,\"client_address\":\"192.0.2.10\"," +
            "\"client_tcp_port\":10075,\"workers\":[{\"worker_id\":\"synthetic-worker\",\"worker_host\":\"synthetic-gameplay\",\"worker_port\":31000," +
            "\"minimum_players\":1,\"maximum_players\":64,\"minimum_players_per_team\":" + minima + ",\"draining\":false}]}";
        Check(MagWorldRegistryConfig.Parse(Registry("[1,1]"), _ => null).Workers.Single().MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 1 }),
            "Two-team registry row refused");
        Throws<ArgumentException>(() => MagWorldRegistryConfig.Parse(Registry("[1,0,1]"), _ => null), "Registry row with three minima accepted");
    }
}
