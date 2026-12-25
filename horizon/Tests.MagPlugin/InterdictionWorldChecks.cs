using System.Net;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using RT.Models.MAG;
using Server.Medius;

internal static partial class LeadershipProgressionChecks
{
    static JsonObject InterdictionProfile() => JsonNode.Parse("""
        {"profile_id":"synthetic-interdiction","game_type":5,"attacking_faction":0,"defending_faction":2,
         "maximum_players":128,"team_capacity":64,"squad_capacity":8,"squad_counts":[8,8],
         "bot_fill_total":128,"human_capacity":32,"human_team_capacity":16}
        """)!.AsObject();

    static bool InterdictionHello(JsonObject profile, bool bots, out GameplayBridgeResponse hello) =>
        GameplayBridgeResponseCodec.TryParse(JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true,
            error = (string)null, messages = Array.Empty<object>(),
            capabilities = bots ? new[] { "match_profiles_v1", "world_capacity_v1", "bot_fill_v1" } : new[] { "match_profiles_v1", "world_capacity_v1" },
            match_profiles = new[] { profile } }), "synthetic", true, out hello);

    public static void InterdictionWireBoundary()
    {
        var request = new MagJoinGame212Request { TransactionId = 140, Kind = 1, Value0 = 0x08 };
        var payload = MagMessageCodec.SerializeForProtocol(request, 20231, 1793);
        Check(Mag212LobbyTranslation.TryParseLobbyRequest(payload, 20231, out var parsed) &&
            parsed is MagRetailJoinGameRequest { Preference: 1, Value: 5, TransactionId: 140 }, "Native Interdiction mask did not map to internal type 5");
        Check(Mag212LobbyTranslation.GameType212Of(5) == 3 && Mag212LobbyTranslation.GameTypeFromMask(0x02) == 4 &&
            Mag212LobbyTranslation.GameTypeFromMask(0x20) == 3, "Interdiction changed Escalation or legacy Suppression numbering");
        var extra = new MagServerStatusResponse { PlayersInGame = new uint[18], QueueSizes = new uint[18], QueueEnabled = new bool[18],
            MinimumPlayers = new uint[] { 1, 1, 1, 1, 1, 1 } };
        extra.PlayersInGame[15] = 2; extra.QueueSizes[17] = 1; extra.QueueEnabled[15] = extra.QueueEnabled[17] = true;
        var merged = MagLocalGameplayWorlds.Merge(new MagServerStatusResponse { MinimumPlayers = new uint[] { 2, 2, 2, 2 } }, extra, 5);
        var wire = Mag212LobbyTranslation.ToWire(merged, 32);
        var serialized = MagMessageCodec.SerializeForProtocol(wire, 20231, 1793);
        Check(MagMessageCodec.TryParseForProtocol(serialized, 20231, 1793, out var decoded) && decoded is MagServerStatus212Response status &&
            status.Counters0[9] == 2 && status.Counters2[11] == 1 && status.Values174[3] == 1 && status.Values18c[3] == 32 &&
            status.QueueControls[3].Flags.SequenceEqual(new[] { false, true, false, true }), "Interdiction status did not serialize into native slots 9..11");
        Check(new MagServerStatusResponse().PlayersInGame.Length == 12 && Mag212LobbyTranslation.LobbySlots(0) == 12,
            "Legacy status arrays grew without a configured extra world");
    }

    public static void InterdictionSettingsAndProfile() => WithDirectory(directory =>
    {
        var mode = ExtraWorldMode.All.SingleOrDefault(mode => mode.Prefix == "MAG_V212_INTERDICTION");
        Check(mode != null, "Interdiction has no opt-in extra-world configuration");
        Check(ExtraWorldSettings.FromEnvironment(mode, Env(new()), 20231, 1793) == null, "Interdiction is enabled by default");
        var env = new Dictionary<string, string> { ["MAG_LOCAL_DME"] = "1", [MagRetail212CharacterProfile.LocalGameplayVariable] = "1",
            [mode.HostVariable] = "synthetic-interdiction" };
        var settings = ExtraWorldSettings.FromEnvironment(mode, Env(env), 20231, 1793);
        Check(settings.GameType == 5 && settings.WorldCapacity == 128 && settings.MinimumPlayers == 1 && settings.MaximumPlayers == 32 &&
            settings.Options(IPAddress.Loopback, 10073).MinimumPlayersPerTeam.SequenceEqual(new[] { 0, 0 }), "Interdiction defaults lost native capacity or solo bot policy");
        try { ExtraWorldSettings.FromEnvironment(mode, Env(env), 20231, 1740); throw new Exception("1740 accepted Interdiction configuration"); }
        catch (InvalidDataException) { }
        Check(InterdictionHello(InterdictionProfile(), true, out var hello), "Two-faction Interdiction profile was refused");
        var profile = hello.MatchProfiles.Single();
        Check(!profile.ThreeFaction && profile.GameType == 5 && profile.SquadCounts.SequenceEqual(new[] { 8, 8 }) &&
            profile.MaximumPlayers == 128 && profile.TeamCapacity == 64, "Interdiction profile lost its pair or organization");
        foreach (var (field, value) in new[] { ("maximum_players", 129), ("team_capacity", 65) })
        {
            var oversized = InterdictionProfile(); oversized[field] = value;
            Check(!InterdictionHello(oversized, true, out _), "Interdiction accepted a profile above native 128/64 capacity");
        }
        var bad = InterdictionProfile(); bad.Remove("attacking_faction"); bad.Remove("defending_faction");
        bad["factions"] = new JsonArray(0, 1, 2); bad["owner_faction"] = 0;
        Check(!InterdictionHello(bad, true, out _), "Interdiction accepted an Escalation three-faction row");
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter());
        var legacy = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
        try
        {
            try { typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(legacy, new object[] { hello });
                throw new Exception("A legacy world exposed Interdiction rows"); }
            catch (TargetInvocationException e) when (e.InnerException is IOException) { }
        }
        finally { legacy.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
        var host = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, settings.Options(IPAddress.Loopback, 10073));
        try
        {
            typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { hello });
            Check(host.UsesFactionMatchmaking, "Interdiction pair was not retained");
            var selected = MagFactionMatchmaking.Select(new[] { new MagQueuedHuman("synthetic-human", 5, 0, 1) }, hello.MatchProfiles,
                1, 32, new[] { 0, 0 }, _ => 0);
            Check(selected?.Players.Count == 1, "Bot-filled Interdiction could not form with one human");
            Check(InterdictionHello(InterdictionProfile(), false, out var noBots), "Synthetic hello without bot capability failed to decode");
            try { typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { noBots });
                throw new Exception("Interdiction bot-filled profile accepted without bot_fill_v1"); }
            catch (TargetInvocationException e) when (e.InnerException is IOException) { }
        }
        finally { host.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
    });

    public static void InterdictionOneHumanAdmission() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try
        {
            async Task Run()
            {
                Check(InterdictionHello(InterdictionProfile(), true, out var hello), "Interdiction profile did not decode");
                await using var worker = new FixtureBridge(Array.Empty<string>())
                {
                    CustomizeReply = (request, response) =>
                    {
                        if (request["op"]!.GetValue<string>() == "select_match_profile")
                            response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone(),
                                ["profile_id"] = "synthetic-interdiction", ["game_type"] = 5, ["attacking_faction"] = 0, ["defending_faction"] = 2 };
                        return response;
                    }
                };
                var main = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
                var options = new LocalDmeHostOptions(20231, 5, 1, 32, new[] { 0, 0 }, null, IPAddress.Loopback, 10073, worldCapacity: 128)
                    { GameplayProtocol = 1793, PartialFactionPairs = true };
                var extra = new LocalDmeHost(worker.Client, store, options);
                typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(extra, new object[] { hello });
                var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
                typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(extra, new Server.Dme.Models.World(manager, 20231, 32));
                typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(extra, true);
                typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(extra, true);
                extra.MetricsWorld = "interdiction";
                await using var worlds = IntentWorlds(main, extra, 5);
                string metricsBefore = MagMetrics.Shared.Render();
                double Counted(string series) => MetricsChecks.Value(MagMetrics.Shared.Render(), series) - MetricsChecks.Value(metricsBefore, series);
                var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                var session = MakeSession(store, 20231, "alpha", 1);
                worlds.QueueJoin(session, Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 141, Kind = 1, Value0 = 0x08 }),
                    message => { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); }, () => true);
                Check((await reply.Task.WaitAsync(AdmissionTimeout)).Result == 0, "One human could not enter the configured bot-filled Interdiction world");
                Check(main.World == null && extra.World.Clients.Count == 1 && worlds.Status(1).QueueSizes[15] == 1,
                    "Interdiction admission reached the main world or lost its status row");
                Check(Counted("mag_admissions_total{world=\"interdiction\",result=\"accepted\"}") == 1 &&
                    Counted("mag_queue_wait_seconds_count{mode=\"interdiction\"}") == 1, "The extra world's admission or queue wait was not counted under its own name");
                var scrape = MagMetrics.Capture(null, main, worlds, null, null, DateTime.UtcNow, "1.2.3");
                Check(scrape.Contains("mag_world_open{world=\"gameplay\",") && scrape.Contains("mag_world_open{world=\"interdiction\",") &&
                    MetricsChecks.Value(scrape, "mag_match_humans{world=\"interdiction\",mode=\"interdiction\",side=\"attacker\"}") +
                    MetricsChecks.Value(scrape, "mag_match_humans{world=\"interdiction\",mode=\"interdiction\",side=\"defender\"}") == 1,
                    "The extra world's match is missing from a scrape");
                var configure = worker.Latest("configure_match");
                Check(configure["protocol"]!.GetValue<int>() == 1793 && configure["minimum_players"]!.GetValue<int>() == 1 &&
                    configure["minimum_players_per_team"]!.AsArray().All(n => n!.GetValue<int>() == 0), "Interdiction did not configure the solo bot startup policy");
            }
            Run().GetAwaiter().GetResult();
        }
        finally { Server.Medius.Program.Settings.MagApplicationId = previousApp; }
    });
}
