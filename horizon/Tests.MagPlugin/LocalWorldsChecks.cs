using System.IO;
using System.Net;
using System.Reflection;
using System.Text.Json;
using RT.Models.MAG;
using Server.Medius;

// Two local worlds by game type (the 2.12 Domination test world). Invented accounts,
// profiles and settings; no worker process, game data or network service.
internal static partial class LeadershipProgressionChecks
{
    static Func<string, string> Env(Dictionary<string, string> values) => name => values.TryGetValue(name, out var value) ? value : null;
    static Dictionary<string, string> V212Base() => new()
    {
        ["MAG_LOCAL_DME"] = "1", [MagRetail212CharacterProfile.LocalGameplayVariable] = "1",
        [ExtraWorldSettings.HostVariable] = "synthetic-domination"
    };

    public static void LocalWorldSettings()
    {
        Check(ExtraWorldSettings.FromEnvironment(Env(new()), 20231, 1793) == null, "An unset extra world was enabled");
        Check(ExtraWorldSettings.FromEnvironment(Env(new() { ["MAG_LOCAL_DME"] = "1" }), 20231, 1740) == null,
            "A v1.0 server without the variable changed");
        foreach (var name in new[] { "MAG_V212_DOMINATION_GAMEPLAY_PORT", "MAG_V212_DOMINATION_MINIMUM_PLAYERS" })
        {
            try { ExtraWorldSettings.FromEnvironment(Env(new() { [name] = "2" }), 20231, 1793); throw new Exception(name + " without a host was accepted"); }
            catch (InvalidDataException) { }
        }
        var defaults = ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793);
        Check(defaults == new ExtraWorldSettings("synthetic-domination", 31000, 2, 32, 256), $"Unexpected defaults: {defaults}");
        var options = defaults.Options(IPAddress.Parse("192.0.2.10"), 10073);
        Check(options.GameType == 2 && options.GameplayProtocol == 1793 && options.PartialFactionPairs && options.WorldCapacity == 256 &&
            options.MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 1 }) && options.WorkerId == null, "Extra world options lost their mode or pairs");
        var tuned = V212Base();
        tuned["MAG_V212_DOMINATION_GAMEPLAY_PORT"] = "31001"; tuned["MAG_V212_DOMINATION_MAXIMUM_PLAYERS"] = "8";
        tuned["MAG_V212_DOMINATION_MINIMUM_PLAYERS"] = "2"; tuned["MAG_V212_DOMINATION_WORLD_CAPACITY"] = "64";
        Check(ExtraWorldSettings.FromEnvironment(Env(tuned), 20231, 1793) == new ExtraWorldSettings("synthetic-domination", 31001, 2, 8, 64),
            "Configured extra world values were not applied");
        foreach (var (name, value) in new[] { ("MAG_V212_DOMINATION_GAMEPLAY_PORT", "0"), ("MAG_V212_DOMINATION_MAXIMUM_PLAYERS", "65"),
            ("MAG_V212_DOMINATION_MINIMUM_PLAYERS", "1"), ("MAG_V212_DOMINATION_WORLD_CAPACITY", "257"), (ExtraWorldSettings.HostVariable, "bad host"),
            ("MAG_WORLD_REGISTRY", "/synthetic/registry.json"), ("MAG_LOCAL_DME", "0"), (MagRetail212CharacterProfile.LocalGameplayVariable, "0") })
        {
            var bad = V212Base(); bad[name] = value;
            try { ExtraWorldSettings.FromEnvironment(Env(bad), 20231, 1793); throw new Exception($"{name}={value} was accepted"); }
            catch (InvalidDataException) { }
        }
        // Only the 2.12 local gameplay profile may name an extra world.
        foreach (var (application, protocol) in new[] { (20231, 1740u), (20230, 1793u) })
        {
            try { ExtraWorldSettings.FromEnvironment(Env(V212Base()), application, protocol); throw new Exception("A non-2.12 server named an extra world"); }
            catch (InvalidDataException) { }
        }

        // Status: the extra world's Domination rows join the main world's.
        var main = new MagServerStatusResponse { MinimumPlayers = new uint[] { 1, 1, 1, 1 } };
        main.PlayersInGame[0] = 3; main.QueueEnabled[0] = true; main.QueueEnabled[2] = true;
        var extra = new MagServerStatusResponse { MinimumPlayers = new uint[] { 2, 2, 2, 2 } };
        extra.PlayersInGame[6] = 2; extra.QueueSizes[8] = 1; extra.QueueEnabled[6] = true; extra.QueueEnabled[8] = true;
        var merged = MagLocalGameplayWorlds.Merge(main, extra, 2);
        Check(merged.PlayersInGame[0] == 3 && merged.PlayersInGame[6] == 2 && merged.QueueSizes[8] == 1 &&
            merged.QueueEnabled[0] && merged.QueueEnabled[2] && merged.QueueEnabled[6] && merged.QueueEnabled[8] && !merged.QueueEnabled[7],
            "Merged status lost a world's rows");
        Check(merged.MinimumPlayers.SequenceEqual(new uint[] { 1, 1, 2, 1 }), "Only the extra mode takes the extra world's minimum");
        Check(MagLocalGameplayWorlds.Merge(main, null, 2) == main, "A missing extra world changed the main status");
    }

    static MagRetailJoinGameRequest Join(uint gameType, int transaction) =>
        new() { Preference = 1, Value = gameType, TransactionId = transaction };

    static uint CreateFaction(LocalCharacterStore store, string account, string name, byte faction)
    {
        var request = new MagCreateCharacterRequest { AccountName = name, Faction = faction, UniverseId = 26, NpId = new byte[36] };
        Check(store.CreateForAccount(request, account).Result == MagNetResult.Success, "Synthetic character creation failed");
        return store.ReadForAccount(account).Single().Id;
    }

    /// <summary>Joins reach the world serving their mode; an absent extra world and a faction no
    /// advertised pair serves are refused with result 2 at once, never left queued.</summary>
    public static void LocalWorldRouting() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        int previousApp = settings.MagApplicationId;
        settings.MagApplicationId = 20231;
        try
        {
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
            uint valor = CreateFaction(store, "alpha", "Alpha", 0);
            uint raven = CreateFaction(store, "bravo", "Bravo", 1);
            // Nothing listens on the discard port; no request below reaches a worker.
            var main = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
            var worlds = new MagLocalGameplayWorlds(main, 2, () => throw new InvalidDataException("synthetic"), 20231,
                IPAddress.Loopback, 1793, null);
            Check(worlds.UsesFactionMatchmaking && worlds.Extra == null, "Local worlds must queue every join");
            var session = MakeSession(store, 20231, "alpha", valor);
            var replies = new List<MagPluginClientMessage>();
            worlds.QueueJoin(session, Join(2, 41), replies.Add, () => true);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 41 },
                "A join for an unavailable extra world was not refused at once");
            // The main world (not started) refuses its own direct join through the same send.
            replies.Clear();
            worlds.QueueJoin(session, Join(0, 42), replies.Add, () => true);
            for (int i = 0; i < 100 && replies.Count == 0; i++) Thread.Sleep(20);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 42 },
                "A main-world join was not answered through the queue send");

            // An extra world that serves one faction pair: Valor waits, Raven is refused.
            var options = ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793).Options(IPAddress.Loopback, 10073);
            var profile = new { profile_id = "synthetic-dom-valor-sver", game_type = 2, attacking_faction = 0, defending_faction = 2,
                maximum_players = 64, team_capacity = 32 };
            byte[] reply = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true, error = (string)null,
                messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1" }, match_profiles = new[] { profile } });
            Check(GameplayBridgeResponseCodec.TryParse(reply, "synthetic", true, out var hello), "Synthetic profile hello rejected");
            var initialize = typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!;
            var strict = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, Strict(options));
            try { initialize.Invoke(strict, new object[] { hello }); throw new Exception("A partial pair set was accepted without the option"); }
            catch (TargetInvocationException error) when (error.InnerException is IOException) { }
            var extra = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
            initialize.Invoke(extra, new object[] { hello });
            Check(extra.UsesFactionMatchmaking, "The partial pair profile was not kept");
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(extra, new Server.Dme.Models.World(manager, 20231, 64));
            typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(extra, true);
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(extra, true);
            replies.Clear();
            extra.QueueJoin(MakeSession(store, 20231, "bravo", raven), Join(2, 43), replies.Add, () => true);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 43 },
                "A faction no pair serves was not refused at once");
            Check(extra.Status(1).QueueSizes.Sum(size => (int)size) == 0, "The refused faction kept a queue entry");
            extra.CancelQueuedJoin(session);
            extra.DisposeAsync().AsTask().GetAwaiter().GetResult();
            strict.DisposeAsync().AsTask().GetAwaiter().GetResult();
            worlds.DisposeAsync().AsTask().GetAwaiter().GetResult();
        }
        finally { settings.MagApplicationId = previousApp; }
    });

    static LocalDmeHostOptions Strict(LocalDmeHostOptions options) => new(options.ApplicationId, options.GameType,
        options.StartupPolicy.MinimumPlayers, options.StartupPolicy.MaximumPlayers, options.MinimumPlayersPerTeam.ToArray(),
        options.AllowedFactions.ToArray(), options.AdvertisedAddress, options.GameTcpPort, worldCapacity: options.WorldCapacity)
    { GameplayProtocol = options.GameplayProtocol };
}
