using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using RT.Models.MAG;
using Server.Medius;

// Invented accounts, characters and match profiles in a temporary store; no game data or captures.
internal static partial class LeadershipProgressionChecks
{
    // A 2.12 Sabotage worker serving one map from two attackers: Valor and Raven against S.V.E.R.
    static readonly (string Id, byte Attacker)[] SabotageRows = { ("synthetic-sab-valor", 0), ("synthetic-sab-raven", 1) };

    static JsonArray SabotageProfiles() => new(SabotageRows.Select(row => (JsonNode)new JsonObject {
        ["profile_id"] = row.Id, ["game_type"] = 0, ["attacking_faction"] = row.Attacker, ["defending_faction"] = 2,
        ["maximum_players"] = 64, ["team_capacity"] = 32, ["bot_fill_total"] = 16 }).ToArray());

    static GameplayBridgeResponse SabotageHello()
    {
        Check(GameplayBridgeResponseCodec.TryParse(JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true,
            error = (string)null, messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1", "bot_fill_v1" },
            match_profiles = SabotageProfiles() }), "synthetic", true, out var hello), "Two-row Sabotage hello did not decode");
        return hello;
    }

    static FixtureBridge SabotageWorker() => new(new[] { "match_profiles_v1", "bot_fill_v1" })
    {
        CustomizeReply = (request, response) =>
        {
            string op = request["op"]!.GetValue<string>();
            if (op == "hello") response["match_profiles"] = SabotageProfiles();
            if (op == "select_match_profile")
            {
                var row = SabotageRows.Single(row => row.Id == request["profile_id"]!.GetValue<string>());
                response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone(),
                    ["profile_id"] = row.Id, ["game_type"] = 0, ["attacking_faction"] = row.Attacker, ["defending_faction"] = 2 };
            }
            return response;
        }
    };

    // Runs with the main world's legacy settings as the 2.12 Sabotage world configures them.
    static void WithMainWorldSettings(uint protocol, int[] allowedFactions, Action test)
    {
        var settings = Server.Medius.Program.Settings;
        var previous = (settings.MagApplicationId, settings.MagProtocolVersion, settings.MagGameType, settings.MagMinimumPlayers,
            settings.MagMaximumPlayers, settings.MagMinimumPlayersPerTeam, settings.MagAllowedFactions);
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = protocol; settings.MagGameType = 0;
            settings.MagMinimumPlayers = 1; settings.MagMaximumPlayers = 64; settings.MagMinimumPlayersPerTeam = new[] { 0, 0 };
            settings.MagAllowedFactions = allowedFactions;
            test();
        }
        finally
        {
            (settings.MagApplicationId, settings.MagProtocolVersion, settings.MagGameType, settings.MagMinimumPlayers,
                settings.MagMaximumPlayers, settings.MagMinimumPlayersPerTeam, settings.MagAllowedFactions) = previous;
        }
    }

    static bool[] SabotageQueues(LocalDmeHost host) => host.Status(1).QueueEnabled.Take(3).ToArray();

    static void MakeAdmissible(LocalDmeHost host)
    {
        var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
        typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(host, new Server.Dme.Models.World(manager, 20231, 64));
        typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(host, true);
        typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(host, true);
    }

    static void InitializeProfiles(LocalDmeHost host, GameplayBridgeResponse hello) =>
        typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { hello });

    /// <summary>The 2.12 main world accepts a worker that serves only some faction pairs, enables the queues its rows
    /// imply, and drops rows outside MagAllowedFactions; a v1.0 main world still requires every pair.</summary>
    public static void MainWorldPartialFactionPairs() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter());
        var hello = SabotageHello();

        WithMainWorldSettings(1740, null, () =>
        {
            var legacy = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
            try
            {
                try { InitializeProfiles(legacy, hello); throw new Exception("A v1.0 main world accepted partial faction pairs"); }
                catch (TargetInvocationException e) when (e.InnerException is IOException) { }
            }
            finally { legacy.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
        });

        foreach (var (allowed, queues) in new (int[] Allowed, bool[] Queues)[] {
            (null, new[] { true, true, true }), (new[] { 0, 1, 2 }, new[] { true, true, true }), (new[] { 0, 2 }, new[] { true, false, true }) })
            WithMainWorldSettings(1793, allowed, () =>
            {
                var host = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
                try
                {
                    InitializeProfiles(host, hello);
                    MakeAdmissible(host);
                    Check(host.UsesFactionMatchmaking, "The 2.12 main world did not take its worker's match profiles");
                    Check(SabotageQueues(host).SequenceEqual(queues),
                        $"allowed {(allowed == null ? "unset" : string.Join(",", allowed))}: Sabotage queues {string.Join(",", SabotageQueues(host))}");
                    Check(host.Status(1).QueueEnabled.Skip(3).All(enabled => !enabled), "A Sabotage-only main world enabled another mode");
                    // Character creation (the MAPS hello faction mask) offers exactly the factions that can queue.
                    uint mask = MagFactionAvailability.Mask(allowed);
                    Check(Enumerable.Range(0, 3).All(f => ((mask >> f & 1) != 0) == queues[f]) && (allowed?.Length == 2 ? mask == 5 : mask == 7),
                        $"allowed {(allowed == null ? "unset" : string.Join(",", allowed))}: faction mask {mask} disagrees with the Sabotage queues");
                }
                finally { host.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
            });

        WithMainWorldSettings(1793, new[] { 1 }, () =>
        {
            var host = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
            try
            {
                try { InitializeProfiles(host, hello); throw new Exception("A main world kept rows no allowed faction serves"); }
                catch (TargetInvocationException e) when (e.InnerException is IOException) { }
            }
            finally { host.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
        });
    });

    /// <summary>Queued 2.12 Sabotage humans form on the oldest human's faction; a S.V.E.R. human who is oldest meets
    /// the attacker faction that has humans queued.</summary>
    public static void MainWorldSelectsByOldestQueuedFaction() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter())
            { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        foreach (var (account, faction) in new[] { ("valor", (byte)0), ("raven", (byte)1), ("sver", (byte)2) })
            Check(store.CreateForAccount(new MagCreateCharacterRequest { AccountName = account, Faction = faction, UniverseId = 26,
                NpId = new byte[36] }, account).Result == MagNetResult.Success, "Synthetic character creation failed");

        // Each case queues humans while formation is held, then releases it once: the selected row is the outcome.
        foreach (var (queue, expected) in new (string[] Queue, string Expected)[] {
            (new[] { "raven" }, "synthetic-sab-raven"),
            (new[] { "valor" }, "synthetic-sab-valor"),
            (new[] { "raven", "valor" }, "synthetic-sab-raven"),
            (new[] { "valor", "raven" }, "synthetic-sab-valor"),
            (new[] { "sver", "raven" }, "synthetic-sab-raven"),
            (new[] { "sver", "valor" }, "synthetic-sab-valor") })
            WithMainWorldSettings(1793, null, () =>
            {
                async Task Run()
                {
                    await using var worker = SabotageWorker();
                    await using var host = new LocalDmeHost(worker.Client, store);
                    var hello = await worker.Client.RequestHelloAsync(new { v = 2, request_id = "synthetic-hello", op = "hello" });
                    typeof(LocalDmeHost).GetMethod("InitializeGameplayHello", HostInternals)!.Invoke(host, new object[] { hello });
                    MakeAdmissible(host);
                    var attempt = typeof(LocalDmeHost).GetField("_nextFormationAttempt", HostInternals)!;
                    attempt.SetValue(host, DateTime.MaxValue);
                    var replies = new List<Task<MagJoinGameResponse>>();
                    int transaction = 200;
                    foreach (var account in queue)
                    {
                        var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                        var session = MakeSession(store, 20231, account, store.ReadForAccount(account).Single().Id);
                        host.QueueJoin(session, new MagRetailJoinGameRequest { TransactionId = transaction++, Preference = 1, Value = 0 },
                            message => { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); }, () => true);
                        replies.Add(reply.Task);
                    }
                    Check(replies.All(reply => !reply.IsCompleted), $"{string.Join(",", queue)}: a held queue answered before formation");
                    attempt.SetValue(host, DateTime.MinValue);
                    typeof(LocalDmeHost).GetMethod("StartMatchmakingPump", HostInternals)!.Invoke(host, null);
                    // Every queued human of the chosen pair is admitted; another attacker stays queued for the next round.
                    bool Served(string account) => account == "sver" || expected.EndsWith(account, StringComparison.Ordinal);
                    var admitted = await Task.WhenAll(queue.Select((account, i) => (account, i)).Where(entry => Served(entry.account))
                        .Select(entry => replies[entry.i])).WaitAsync(AdmissionTimeout);
                    Check(admitted.All(reply => reply.Result == 0), $"{string.Join(",", queue)}: a served human was refused");
                    Check(queue.Select((account, i) => (account, i)).Where(entry => !Served(entry.account)).All(entry => !replies[entry.i].IsCompleted),
                        $"{string.Join(",", queue)}: the other attacker was answered instead of staying queued");
                    var selected = worker.Requests.Where(request => request["op"]!.GetValue<string>() == "select_match_profile")
                        .Select(request => request["profile_id"]!.GetValue<string>()).ToArray();
                    Check(selected.SequenceEqual(new[] { expected }),
                        $"{string.Join(",", queue)}: selected {string.Join(",", selected)}, expected {expected}");
                    var configure = worker.Latest("configure_match");
                    Check(configure["protocol"]!.GetValue<int>() == 1793 && configure["minimum_players"]!.GetValue<int>() == 1 &&
                        configure["minimum_players_per_team"]!.AsArray().All(n => n!.GetValue<int>() == 0),
                        $"{string.Join(",", queue)}: the bot-filled formation lost its one-human startup policy");
                }
                Run().GetAwaiter().GetResult();
            });
    });
}
