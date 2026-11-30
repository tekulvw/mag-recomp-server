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
        Check(ExtraWorldSettings.FromEnvironment(Env(new()), 20231, 1793).Count == 0, "An unset extra world was enabled");
        Check(ExtraWorldSettings.FromEnvironment(Env(new() { ["MAG_LOCAL_DME"] = "1" }), 20231, 1740).Count == 0,
            "A v1.0 server without the variable changed");
        foreach (var name in new[] { "MAG_V212_DOMINATION_GAMEPLAY_PORT", "MAG_V212_DOMINATION_MINIMUM_PLAYERS" })
        {
            try { ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(new() { [name] = "2" }), 20231, 1793); throw new Exception(name + " without a host was accepted"); }
            catch (InvalidDataException) { }
        }
        Check(ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793).Single().Mode == ExtraWorldMode.Domination,
            "The Domination host alone did not configure exactly the Domination world");
        var defaults = ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(V212Base()), 20231, 1793);
        Check(defaults == new ExtraWorldSettings(ExtraWorldMode.Domination, "synthetic-domination", 31000, 2, 32, 256), $"Unexpected defaults: {defaults}");
        var options = defaults.Options(IPAddress.Parse("192.0.2.10"), 10073);
        Check(options.GameType == 2 && options.GameplayProtocol == 1793 && options.PartialFactionPairs && options.WorldCapacity == 256 &&
            options.MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 1 }) && options.WorkerId == null, "Extra world options lost their mode or pairs");
        var tuned = V212Base();
        tuned["MAG_V212_DOMINATION_GAMEPLAY_PORT"] = "31001"; tuned["MAG_V212_DOMINATION_MAXIMUM_PLAYERS"] = "8";
        tuned["MAG_V212_DOMINATION_MINIMUM_PLAYERS"] = "2"; tuned["MAG_V212_DOMINATION_WORLD_CAPACITY"] = "64";
        Check(ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(tuned), 20231, 1793) ==
            new ExtraWorldSettings(ExtraWorldMode.Domination, "synthetic-domination", 31001, 2, 8, 64),
            "Configured extra world values were not applied");
        foreach (var (name, value) in new[] { ("MAG_V212_DOMINATION_GAMEPLAY_PORT", "0"), ("MAG_V212_DOMINATION_MAXIMUM_PLAYERS", "65"),
            ("MAG_V212_DOMINATION_MINIMUM_PLAYERS", "1"), ("MAG_V212_DOMINATION_WORLD_CAPACITY", "257"), (ExtraWorldSettings.HostVariable, "bad host"),
            ("MAG_WORLD_REGISTRY", "/synthetic/registry.json"), ("MAG_LOCAL_DME", "0"), (MagRetail212CharacterProfile.LocalGameplayVariable, "0") })
        {
            var bad = V212Base(); bad[name] = value;
            try { ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(bad), 20231, 1793); throw new Exception($"{name}={value} was accepted"); }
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
            Check(worlds.UsesFactionMatchmaking && worlds.ExtraFor(2) == null, "Local worlds must queue every join");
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
            var options = ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(V212Base()), 20231, 1793).Options(IPAddress.Loopback, 10073);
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

    const string AcquisitionHost = "MAG_V212_ACQUISITION_GAMEPLAY_HOST";
    static Dictionary<string, string> V212Acquisition()
    {
        var values = V212Base(); values[AcquisitionHost] = "synthetic-acquisition";
        return values;
    }

    /// <summary>The Acquisition world's own variables: one human, no per-side minimum, and no effect on
    /// the Domination world's settings.</summary>
    public static void AcquisitionWorldSettings()
    {
        var acquisition = ExtraWorldMode.Acquisition;
        Check(acquisition.GameType == 1 && acquisition.Name == "acquisition" && acquisition.HostVariable == AcquisitionHost &&
            acquisition.PortVariable == "MAG_V212_ACQUISITION_GAMEPLAY_PORT" && acquisition.MinimumPlayersVariable == "MAG_V212_ACQUISITION_MINIMUM_PLAYERS" &&
            acquisition.MaximumPlayersVariable == "MAG_V212_ACQUISITION_MAXIMUM_PLAYERS" && acquisition.WorldCapacityVariable == "MAG_V212_ACQUISITION_WORLD_CAPACITY",
            "Acquisition variables are misnamed");
        Check(ExtraWorldMode.Domination.HostVariable == "MAG_V212_DOMINATION_GAMEPLAY_HOST" && ExtraWorldSettings.HostVariable == ExtraWorldMode.Domination.HostVariable &&
            ExtraWorldMode.Domination.WorldCapacityVariable == "MAG_V212_DOMINATION_WORLD_CAPACITY", "Domination variables changed");
        // Unset: no Acquisition world, so its joins go to the main world as before.
        Check(ExtraWorldSettings.FromEnvironment(acquisition, Env(V212Base()), 20231, 1793) == null, "An unset Acquisition world was enabled");
        foreach (var name in new[] { acquisition.PortVariable, acquisition.MinimumPlayersVariable, acquisition.MaximumPlayersVariable, acquisition.WorldCapacityVariable })
        {
            var orphan = V212Base(); orphan[name] = "2";
            try { ExtraWorldSettings.FromEnvironment(Env(orphan), 20231, 1793); throw new Exception(name + " without its host was accepted"); }
            catch (InvalidDataException) { }
        }
        // Both worlds: Domination first and unchanged, Acquisition with its own defaults.
        var both = ExtraWorldSettings.FromEnvironment(Env(V212Acquisition()), 20231, 1793);
        Check(both.Count == 2 && both[0] == new ExtraWorldSettings(ExtraWorldMode.Domination, "synthetic-domination", 31000, 2, 32, 256) &&
            both[1] == new ExtraWorldSettings(acquisition, "synthetic-acquisition", 31000, 1, 32, 256), "Unexpected two-world settings");
        // Acquisition alone, without Domination.
        var alone = V212Acquisition(); alone.Remove(ExtraWorldSettings.HostVariable);
        Check(ExtraWorldSettings.FromEnvironment(Env(alone), 20231, 1793).Single().Mode == acquisition, "Acquisition alone was not configured");
        var options = both[1].Options(IPAddress.Parse("192.0.2.10"), 10073);
        Check(options.GameType == 1 && options.GameplayProtocol == 1793 && options.PartialFactionPairs && options.WorldCapacity == 256 &&
            options.MinimumPlayersPerTeam.SequenceEqual(new[] { 0, 0 }) && options.StartupPolicy.MinimumPlayers == 1 &&
            options.StartupPolicy.MaximumPlayers == 32 && options.WorkerId == null, "Acquisition world options lost their mode or minima");
        Check(both[0].Options(IPAddress.Parse("192.0.2.10"), 10073).MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 1 }),
            "Domination lost its one human per side");
        var tuned = V212Acquisition();
        tuned[acquisition.PortVariable] = "31002"; tuned[acquisition.MinimumPlayersVariable] = "1";
        tuned[acquisition.MaximumPlayersVariable] = "1"; tuned[acquisition.WorldCapacityVariable] = "128";
        Check(ExtraWorldSettings.FromEnvironment(acquisition, Env(tuned), 20231, 1793) == new ExtraWorldSettings(acquisition, "synthetic-acquisition", 31002, 1, 1, 128),
            "Configured Acquisition values were not applied");
        foreach (var (name, value) in new[] { (acquisition.PortVariable, "0"), (acquisition.MinimumPlayersVariable, "0"),
            (acquisition.MaximumPlayersVariable, "0"), (acquisition.MaximumPlayersVariable, "65"), (acquisition.WorldCapacityVariable, "257"),
            (AcquisitionHost, "bad host"), ("MAG_WORLD_REGISTRY", "/synthetic/registry.json") })
        {
            var bad = V212Acquisition(); bad[name] = value;
            try { ExtraWorldSettings.FromEnvironment(acquisition, Env(bad), 20231, 1793); throw new Exception($"{name}={value} was accepted"); }
            catch (InvalidDataException) { }
        }
        try { ExtraWorldSettings.FromEnvironment(acquisition, Env(V212Acquisition()), 20231, 1740); throw new Exception("A 1740 server named an Acquisition world"); }
        catch (InvalidDataException) { }

        // Status: the Acquisition world's rows and minimum join the main world's; other modes keep theirs.
        var main = new MagServerStatusResponse { MinimumPlayers = new uint[] { 1, 4, 2, 1 } };
        var extra = new MagServerStatusResponse { MinimumPlayers = new uint[] { 9, 1, 9, 9 } };
        extra.PlayersInGame[3] = 1; extra.QueueEnabled[3] = true;
        var merged = MagLocalGameplayWorlds.Merge(main, extra, 1);
        Check(merged.MinimumPlayers.SequenceEqual(new uint[] { 1, 1, 2, 1 }) && merged.PlayersInGame[3] == 1 && merged.QueueEnabled[3],
            "Acquisition status rows were not merged");
    }

    /// <summary>One queued human forms an Acquisition match on a bot-filled profile (no side needs a
    /// human); Domination still needs one human per side.</summary>
    public static void AcquisitionPerTeamMinimum()
    {
        var all = ExtraWorldSettings.FromEnvironment(Env(V212Acquisition()), 20231, 1793);
        var domination = all[0].Options(IPAddress.Loopback, 10073).StartupPolicy;
        var acquisitionOptions = all[1].Options(IPAddress.Loopback, 10073);
        var acquisition = acquisitionOptions.StartupPolicy;
        var valor = new[] { new MagQueuedHuman("valor-1", 1, 0, 1) };
        var botFilled = new MagMatchProfile("synthetic-acq-valor-sver", 1, 0, 2, 64, 32, BotFillTotal: 64);
        var selection = MagFactionMatchmaking.Select(valor, new[] { botFilled }, acquisition.MinimumPlayers, acquisition.MaximumPlayers,
            acquisitionOptions.MinimumPlayersPerTeam.ToArray(), _ => 0);
        Check(selection != null && selection.Players.Count == 1 && selection.Players[0].TicketId == "valor-1",
            "One Valor human could not start Acquisition alone");
        var dominationValor = new[] { new MagQueuedHuman("valor-1", 2, 0, 1) };
        var dominationProfile = new MagMatchProfile("synthetic-dom-valor-sver", 2, 0, 2, 64, 32, BotFillTotal: 64);
        Check(MagFactionMatchmaking.Select(dominationValor, new[] { dominationProfile }, domination.MinimumPlayers, domination.MaximumPlayers,
            new[] { 1, 1 }, _ => 0) == null, "Domination formed with one side empty");
        Check(domination.MinimumPlayers == 2, "Domination's minimum changed");
    }

    static readonly FieldInfo ExtrasField = typeof(MagLocalGameplayWorlds).GetField("_extras", HostInternals)!;
    static void SetExtraHost(MagLocalGameplayWorlds worlds, int gameType, LocalDmeHost host)
    {
        foreach (var extra in (Array)ExtrasField.GetValue(worlds)!)
        {
            var spec = (MagExtraWorldSpec)extra.GetType().GetField("Spec")!.GetValue(extra)!;
            if (spec.GameType == gameType) { extra.GetType().GetField("Host")!.SetValue(extra, host); return; }
        }
        throw new Exception("No extra world for game type " + gameType);
    }

    /// <summary>The live 2.12 Acquisition join (kind 1, mask 0x4, value1 0, clientType 0, partyId 0)
    /// reaches the Acquisition world when one is configured, is refused at once while it is down, and
    /// goes to the main world (refused there as mode_not_current) when none is configured.</summary>
    public static void AcquisitionWorldRouting() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        int previousApp = settings.MagApplicationId;
        settings.MagApplicationId = 20231;
        try
        {
            var join = Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 61, Kind = 1, Value0 = 0x4, Value1 = 0, ClientType = 0, PartyId = 0 });
            Check(join is { Value: 1, Preference: 1, Value1: 0, ClientType: 0, PartyId: 0, TransactionId: 61 }, "Mask 0x4 is not v1.0 Acquisition (1)");
            // Today's refusal by a main world serving only Sabotage.
            Check(LocalDmeHost.JoinRequestRejection(join, true, mode => mode == 0) == "mode_not_current", "The main world accepted Acquisition");

            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
            uint valor = CreateFaction(store, "alpha", "Alpha", 0);
            var session = MakeSession(store, 20231, "alpha", valor);
            var replies = new List<MagPluginClientMessage>();

            // Not configured (Domination only): the join is not an extra world's; the main world answers it.
            var dominationOnly = ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793);
            var mainOnly = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
            var unconfigured = new MagLocalGameplayWorlds(mainOnly, dominationOnly.Select(extra =>
                    new MagExtraWorldSpec(extra.GameType, extra.Mode.Name, () => throw new InvalidDataException("synthetic"))).ToArray(),
                20231, IPAddress.Loopback, 1793, null);
            Check(!unconfigured.ServesExtra(1) && unconfigured.ServesExtra(2) && unconfigured.ExtraGameTypes.SequenceEqual(new[] { 2 }),
                "Acquisition was routed without its variables");
            unconfigured.QueueJoin(session, join, replies.Add, () => true);
            for (int i = 0; i < 100 && replies.Count == 0; i++) Thread.Sleep(20);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 61 }, "The main world did not refuse Acquisition");
            unconfigured.DisposeAsync().AsTask().GetAwaiter().GetResult();

            // Configured: Acquisition has its own world. While it is down the join is refused at once.
            var configured = ExtraWorldSettings.FromEnvironment(Env(V212Acquisition()), 20231, 1793);
            var main = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store);
            var worlds = new MagLocalGameplayWorlds(main, configured.Select(extra =>
                    new MagExtraWorldSpec(extra.GameType, extra.Mode.Name, () => throw new InvalidDataException("synthetic"))).ToArray(),
                20231, IPAddress.Loopback, 1793, null);
            Check(worlds.ServesExtra(1) && worlds.ServesExtra(2) && !worlds.ServesExtra(0) && worlds.ExtraGameTypes.SequenceEqual(new[] { 2, 1 }),
                "Configured worlds serve the wrong modes");
            replies.Clear();
            worlds.QueueJoin(session, join, replies.Add, () => true);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 61 },
                "An Acquisition join for an unavailable world was not refused at once");

            // Started: the join queues in the Acquisition world, not the main world.
            var options = configured[1].Options(IPAddress.Loopback, 10073);
            var profile = new { profile_id = "synthetic-acq-valor-sver", game_type = 1, attacking_faction = 0, defending_faction = 2,
                maximum_players = 64, team_capacity = 32 };
            byte[] hello = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true, error = (string)null,
                messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1" }, match_profiles = new[] { profile } });
            Check(GameplayBridgeResponseCodec.TryParse(hello, "synthetic", true, out var parsed), "Synthetic Acquisition hello rejected");
            var acquisition = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
            typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(acquisition, new object[] { parsed });
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(acquisition, new Server.Dme.Models.World(manager, 20231, 64));
            typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(acquisition, true);
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(acquisition, true);
            SetExtraHost(worlds, 1, acquisition);
            Check(worlds.ExtraFor(1) == acquisition && worlds.ExtraFor(2) == null, "The Acquisition world was not started alone");
            Check(worlds.AdminGameplayHosts().Select(host => host.WorkerId).SequenceEqual(new[] { "gameplay", "acquisition" }),
                "The Acquisition world's admin name is wrong");
            replies.Clear();
            worlds.QueueJoin(session, join, replies.Add, () => true);
            Check(!replies.Any(reply => reply is MagJoinGameResponse), "The Acquisition join was refused");
            Check(acquisition.Status(1).QueueSizes.Sum(size => (int)size) == 1, "The Acquisition join did not queue in the Acquisition world");
            // Domination stays unavailable and is still refused at once.
            replies.Clear();
            worlds.QueueJoin(session, new MagRetailJoinGameRequest { Preference = 1, Value = 2, TransactionId = 62 }, replies.Add, () => true);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 62 }, "Domination was not refused while down");
            worlds.CancelQueuedJoin(session);
            Check(acquisition.Status(1).QueueSizes.Sum(size => (int)size) == 0, "Cancel did not reach the Acquisition world");
            worlds.DisposeAsync().AsTask().GetAwaiter().GetResult();
        }
        finally { settings.MagApplicationId = previousApp; }
    });

    static LocalDmeHostOptions Strict(LocalDmeHostOptions options) => new(options.ApplicationId, options.GameType,
        options.StartupPolicy.MinimumPlayers, options.StartupPolicy.MaximumPlayers, options.MinimumPlayersPerTeam.ToArray(),
        options.AllowedFactions.ToArray(), options.AdvertisedAddress, options.GameTcpPort, worldCapacity: options.WorldCapacity)
    { GameplayProtocol = options.GameplayProtocol };
}
