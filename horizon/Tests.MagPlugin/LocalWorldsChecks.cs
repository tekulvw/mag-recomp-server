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

    public static void DominationSoloBotFill() => WithDirectory(directory =>
    {
        const string flag = "MAG_V212_DOMINATION_DEVELOPMENT_SOLO_BOT_FILL";
        var mode = ExtraWorldMode.Domination;
        var env = V212Base();
        env[flag] = "1";
        var options = ExtraWorldSettings.FromEnvironment(mode, Env(env), 20231, 1793).Options(IPAddress.Loopback, 10073);
        Check(options.StartupPolicy.MinimumPlayers == 1 && options.MinimumPlayersPerTeam.SequenceEqual(new[] { 0, 0 }),
            "Solo Domination did not use a one-human startup policy");

        var solo = new[] { new MagQueuedHuman("solo", 2, 0, 1) };
        var profile = new MagMatchProfile("synthetic-domination", 2, 0, 2, 2, 1, BotFillTotal: 2);
        var humans = profile with { ProfileId = "synthetic-humans", BotFillTotal = null };
        MagFactionSelection Select(params MagMatchProfile[] profiles) => MagFactionMatchmaking.Select(solo, profiles,
            options.StartupPolicy.MinimumPlayers, options.StartupPolicy.MaximumPlayers, options.MinimumPlayersPerTeam.ToArray(), _ => 0);
        Check(Select(humans) == null && Select(humans, profile)?.Profile == profile,
            "A single human may form only the bot-filled Domination row");
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter());
        var host = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
        try
        {
            MagJoinGameResponse noProfiles = null;
            host.QueueJoin(null, Join(2, 1), message => noProfiles = message as MagJoinGameResponse, () => true);
            Check(noProfiles?.Result == 2, "A worker without match profiles accepted a solo Domination queue entry");
            var row = new { profile_id = profile.ProfileId, game_type = 2, attacking_faction = 0, defending_faction = 2,
                maximum_players = 2, team_capacity = 1, bot_fill_total = 2 };
            void Initialize(params string[] capabilities)
            {
                var bytes = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true,
                    error = (string)null, messages = Array.Empty<object>(), capabilities, match_profiles = new[] { row } });
                Check(GameplayBridgeResponseCodec.TryParse(bytes, "synthetic", true, out var hello), "Synthetic Domination hello was invalid");
                typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { hello });
            }
            try { Initialize("match_profiles_v1"); throw new Exception("A bot-filled Domination row without bot_fill_v1 was accepted"); }
            catch (TargetInvocationException e) when (e.InnerException is IOException) { }
            Initialize("match_profiles_v1", "bot_fill_v1");
            MagMatchStartupPolicy Startup(MagMatchProfile p) => (MagMatchStartupPolicy)typeof(LocalDmeHost)
                .GetMethod("StartupFor", HostInternals)!.Invoke(host, new object[] { p })!;
            Check(Startup(profile).MinimumPlayers == 1 && Startup(profile).MinimumPerTeam.SequenceEqual(new[] { 0, 0 }) &&
                Startup(humans).MinimumPlayers == 2 && Startup(humans).MinimumPerTeam.SequenceEqual(new[] { 1, 1 }),
                "Selected Domination profiles lost their per-profile configure_match minima");
        }
        finally { host.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
    });

    public static void DominationSoloSettings()
    {
        const string flag = "MAG_V212_DOMINATION_DEVELOPMENT_SOLO_BOT_FILL";
        var mode = ExtraWorldMode.Domination;
        void Refused(Dictionary<string, string> env, int application = 20231, uint protocol = 1793)
        {
            try { ExtraWorldSettings.FromEnvironment(Env(env), application, protocol); throw new Exception("Invalid solo Domination settings were accepted"); }
            catch (InvalidDataException) { }
        }
        foreach (var value in new[] { "true", "2", " 1" })
        {
            var bad = V212Base(); bad[flag] = value;
            Refused(bad);
            try { ExtraWorldSettings.CheckDominationSoloStartup(Env(new() { ["MAG_LOCAL_DME"] = "1", [flag] = value })); throw new Exception("An invalid solo Domination value passed startup"); }
            catch (InvalidDataException) { }
        }
        Refused(new() { [flag] = "1" });
        foreach (var off in new[] { "0", "" })
        {
            var disabled = V212Base(); disabled[flag] = off;
            var ordinary = ExtraWorldSettings.FromEnvironment(mode, Env(disabled), 20231, 1793);
            Check(ordinary.MinimumPlayers == 2 && ordinary.MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 1 }),
                $"Solo Domination set to '{off}' changed ordinary startup");
            Check(ExtraWorldSettings.FromEnvironment(Env(new() { [flag] = off }), 20231, 1793).Count == 0,
                $"Solo Domination set to '{off}' without a Domination world refused startup");
        }
        // Off (unset, empty or 0) never refuses startup, whatever the DME and registry settings; only 1 needs
        // MAG_LOCAL_DME=1 and no MAG_WORLD_REGISTRY.
        foreach (var dme in new[] { null, "0", "1" })
            foreach (var registry in new[] { null, "registry.json" })
            {
                var env = new Dictionary<string, string> { ["MAG_LOCAL_DME"] = dme, ["MAG_WORLD_REGISTRY"] = registry };
                foreach (var off in new[] { null, "", "0" })
                    ExtraWorldSettings.CheckDominationSoloStartup(Env(new Dictionary<string, string>(env) { [flag] = off }));
                bool allowed = dme == "1" && registry == null;
                try
                {
                    ExtraWorldSettings.CheckDominationSoloStartup(Env(new Dictionary<string, string>(env) { [flag] = "1" }));
                    Check(allowed, $"Solo Domination started with MAG_LOCAL_DME={dme} and MAG_WORLD_REGISTRY={registry}");
                }
                catch (InvalidDataException) { Check(!allowed, "Solo Domination refused a local DME without a registry"); }
            }
        var enabled = V212Base(); enabled[flag] = "1";
        Refused(enabled, protocol: 1740);
        Refused(enabled, application: 20230);
        foreach (var (name, value) in new[] { ("MAG_LOCAL_DME", "0"), ("MAG_V212_LOCAL_GAMEPLAY", "0"), ("MAG_WORLD_REGISTRY", "registry.json") })
            Refused(new Dictionary<string, string>(enabled) { [name] = value });
        enabled[mode.MinimumPlayersVariable] = "3";
        Check(ExtraWorldSettings.FromEnvironment(mode, Env(enabled), 20231, 1793).MinimumPlayers == 3,
            "Solo Domination ignored the configured human minimum");
        enabled[mode.MinimumPlayersVariable] = "1";
        Check(ExtraWorldSettings.FromEnvironment(mode, Env(enabled), 20231, 1793).MinimumPlayers == 1,
            "The opt-in rejected an explicit minimum of one");
        enabled[mode.MaximumPlayersVariable] = "1";
        Refused(enabled);
    }

    /// <summary>The result byte a 2.12 session is sent for a lobby answer.</summary>
    static sbyte Sent212(object reply) => Mag212LobbyTranslation.ToWire((MagJoinGameResponse)reply).Result;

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
            Check(Sent212(replies[0]) == 3, "An unavailable extra world is not \"queue disabled\" on 2.12");
            // The main world (not started) refuses its own direct join through the same send.
            replies.Clear();
            worlds.QueueJoin(session, Join(0, 42), replies.Add, () => true);
            for (int i = 0; i < 100 && replies.Count == 0; i++) Thread.Sleep(20);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 42 },
                "A main-world join was not answered through the queue send");
            Check(Sent212(replies[0]) == 3, "A main world that is not up is not \"queue disabled\" on 2.12");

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
            Check(Sent212(replies[0]) == 4, "An unserved faction is not named on 2.12");
            // The same session asks for a mode this world does not have, by location, and once the world is down.
            foreach (var (request, sent) in new[] { (Join(0, 44), 3), (new MagRetailJoinGameRequest { Preference = 2, Value = 2, TransactionId = 45 }, 2) })
            {
                replies.Clear();
                extra.QueueJoin(session, request, replies.Add, () => true);
                Check(replies.Single() is MagJoinGameResponse { Result: 2 } && Sent212(replies[0]) == sent, $"Join {request.TransactionId} was not refused with {sent}");
            }
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(extra, false);
            replies.Clear();
            extra.QueueJoin(session, Join(2, 46), replies.Add, () => true);
            Check(replies.Single() is MagJoinGameResponse { Result: 2 } && Sent212(replies[0]) == 3, "A world that is down is not \"queue disabled\" on 2.12");
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(extra, true);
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
            Check(Sent212(replies[0]) == 3, "A mode with no world is not \"queue disabled\" on 2.12");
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
            Check(MetricsChecks.Value(MagMetrics.Capture(null, null, worlds, null, null, DateTime.UtcNow, null), "mag_queue_humans{mode=\"acquisition\"}") == 1,
                "A human waiting in an extra world's queue is missing from the metrics");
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

    const string EscalationHost = "MAG_V212_ESCALATION_GAMEPLAY_HOST";
    static Dictionary<string, string> V212Escalation()
    {
        var values = V212Base(); values.Remove(ExtraWorldSettings.HostVariable); values[EscalationHost] = "synthetic-escalation";
        return values;
    }

    /// <summary>The Escalation world's own variables, off when its host is unset: one human by default, per-faction
    /// minima (Valor, Raven, S.V.E.R.), and its status rows reaching the 2.12 slots 3..5.</summary>
    public static void EscalationWorldSettings()
    {
        var escalation = ExtraWorldMode.Escalation;
        Check(escalation.GameType == 4 && escalation.Name == "escalation" && escalation.ThreeFactions && escalation.HostVariable == EscalationHost &&
            escalation.PortVariable == "MAG_V212_ESCALATION_GAMEPLAY_PORT" && escalation.MinimumPlayersVariable == "MAG_V212_ESCALATION_MINIMUM_PLAYERS" &&
            escalation.MinimumPerFactionVariable == "MAG_V212_ESCALATION_MINIMUM_PER_FACTION" &&
            escalation.MaximumPlayersVariable == "MAG_V212_ESCALATION_MAXIMUM_PLAYERS" && escalation.WorldCapacityVariable == "MAG_V212_ESCALATION_WORLD_CAPACITY",
            "Escalation variables are misnamed");
        Check(!ExtraWorldMode.Domination.ThreeFactions && !ExtraWorldMode.Acquisition.ThreeFactions &&
            ExtraWorldMode.All.SequenceEqual(new[] { ExtraWorldMode.Domination, ExtraWorldMode.Acquisition, escalation, ExtraWorldMode.Interdiction }), "Mode order changed");
        // Unset: no Escalation world; the other worlds are as before.
        Check(ExtraWorldSettings.FromEnvironment(escalation, Env(V212Base()), 20231, 1793) == null &&
            ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793).Single().Mode == ExtraWorldMode.Domination, "An unset Escalation world was enabled");
        foreach (var name in new[] { escalation.PortVariable, escalation.MinimumPlayersVariable, escalation.MinimumPerFactionVariable,
            escalation.MaximumPlayersVariable, escalation.WorldCapacityVariable })
        {
            var orphan = V212Base(); orphan[name] = "1";
            try { ExtraWorldSettings.FromEnvironment(Env(orphan), 20231, 1793); throw new Exception(name + " without its host was accepted"); }
            catch (InvalidDataException) { }
        }
        // Only Escalation reads a per-faction variable.
        var domination = V212Base(); domination["MAG_V212_DOMINATION_MINIMUM_PER_FACTION"] = "bad";
        Check(ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(domination), 20231, 1793).MinimumPerFaction == null,
            "Domination read a per-faction variable");

        var defaults = ExtraWorldSettings.FromEnvironment(escalation, Env(V212Escalation()), 20231, 1793);
        Check(defaults == new ExtraWorldSettings(escalation, "synthetic-escalation", 31000, 1, 32, 256) && defaults.MinimumPerFaction == null &&
            defaults.MinimumPlayersPerTeam.SequenceEqual(new[] { 0, 0, 0 }), $"Unexpected Escalation defaults: {defaults}");
        var options = defaults.Options(IPAddress.Parse("192.0.2.10"), 10073);
        Check(options.GameType == 4 && options.GameplayProtocol == 1793 && options.PartialFactionPairs && options.WorldCapacity == 256 &&
            options.MinimumPlayersPerTeam.SequenceEqual(new[] { 0, 0, 0 }) && options.StartupPolicy.MinimumPlayers == 1 &&
            options.StartupPolicy.MaximumPlayers == 32 && options.StartupPolicy.TeamCount == 3 && options.WorkerId == null,
            "Escalation world options lost their mode or minima");
        // The live lab: Valor and S.V.E.R. one human each, Raven bots only.
        var lab = V212Escalation();
        lab[escalation.PortVariable] = "31003"; lab[escalation.MinimumPerFactionVariable] = "1,0,1";
        lab[escalation.MaximumPlayersVariable] = "16"; lab[escalation.WorldCapacityVariable] = "96";
        var tuned = ExtraWorldSettings.FromEnvironment(escalation, Env(lab), 20231, 1793);
        Check(tuned.Port == 31003 && tuned.MinimumPlayers == 1 && tuned.MaximumPlayers == 16 && tuned.WorldCapacity == 96 &&
            tuned.MinimumPerFaction.SequenceEqual(new[] { 1, 0, 1 }), "Configured Escalation values were not applied");
        var labOptions = tuned.Options(IPAddress.Loopback, 10073);
        Check(labOptions.MinimumPlayersPerTeam.SequenceEqual(new[] { 1, 0, 1 }) && labOptions.StartupPolicy.MinimumPlayers == 2,
            "Per-faction minima did not reach the world");
        foreach (var (name, value) in new[] { (escalation.MinimumPerFactionVariable, "1,0"), (escalation.MinimumPerFactionVariable, "1,0,1,0"),
            (escalation.MinimumPerFactionVariable, "1, 0,1"), (escalation.MinimumPerFactionVariable, "-1,0,1"), (escalation.MinimumPerFactionVariable, "a,0,1"),
            (escalation.MinimumPerFactionVariable, "33,0,0"), (escalation.MinimumPerFactionVariable, "11,11,11"), (escalation.MinimumPerFactionVariable, ","),
            (escalation.MinimumPlayersVariable, "0"), (escalation.MaximumPlayersVariable, "65"), (escalation.WorldCapacityVariable, "257"),
            (EscalationHost, "bad host"), ("MAG_WORLD_REGISTRY", "/synthetic/registry.json") })
        {
            var bad = V212Escalation(); bad[name] = value;
            if (name == escalation.MinimumPerFactionVariable && value == "11,11,11") bad[escalation.MaximumPlayersVariable] = "32";
            try { ExtraWorldSettings.FromEnvironment(escalation, Env(bad), 20231, 1793); throw new Exception($"{name}={value} was accepted"); }
            catch (InvalidDataException) { }
        }
        try { ExtraWorldSettings.FromEnvironment(escalation, Env(V212Escalation()), 20231, 1740); throw new Exception("A 1740 server named an Escalation world"); }
        catch (InvalidDataException) { }
        // All three worlds, in startup order.
        var all = V212Escalation(); all[ExtraWorldSettings.HostVariable] = "synthetic-domination"; all[AcquisitionHost] = "synthetic-acquisition";
        Check(ExtraWorldSettings.FromEnvironment(Env(all), 20231, 1793).Select(world => world.GameType).SequenceEqual(new[] { 2, 1, 4 }),
            "Three extra worlds not configured in order");

        // Status: the main world's 12 slots grow to hold the Escalation row, which 2.12 shows in slots 3..5.
        var main = new MagServerStatusResponse { MinimumPlayers = new uint[] { 2, 2, 2, 2 } };
        main.PlayersInGame[0] = 3; main.QueueEnabled[0] = true;
        int slots = Mag212LobbyTranslation.LobbySlots(4);
        var extra = new MagServerStatusResponse { MinimumPlayers = new uint[] { 9, 9, 9, 9, 1 }, PlayersInGame = new uint[slots],
            QueueSizes = new uint[slots], QueueEnabled = new bool[slots] };
        extra.PlayersInGame[12] = 2; extra.QueueSizes[14] = 1;
        for (int f = 0; f < 3; f++) extra.QueueEnabled[12 + f] = true;
        var merged = MagLocalGameplayWorlds.Merge(main, extra, 4);
        Check(merged.PlayersInGame.Length == 15 && merged.QueueSizes.Length == 15 && merged.QueueEnabled.Length == 15 &&
            merged.PlayersInGame[0] == 3 && merged.PlayersInGame[12] == 2 && merged.QueueSizes[14] == 1 &&
            merged.QueueEnabled[0] && merged.QueueEnabled[12] && merged.QueueEnabled[14] &&
            merged.MinimumPlayers.SequenceEqual(new uint[] { 2, 2, 2, 2, 1 }), "Escalation status rows were not merged");
        var wire = Mag212LobbyTranslation.ToWire(merged, 32);
        Check(wire.Counters0[0] == 3 && wire.Counters0[3] == 2 && wire.Counters2[5] == 1 &&
            wire.QueueControls[1].Flags.SequenceEqual(new[] { false, true, true, true }) && wire.QueueControls[0].Flags[1] &&
            wire.Values174[1] == 1 && wire.Values18c[1] == 32, "Escalation rows not in 2.12 slots 3..5");
        // Without an Escalation world the main world's status is untouched.
        var plain = new MagServerStatusResponse { MinimumPlayers = new uint[] { 1, 1, 1, 1 } };
        var twelve = MagLocalGameplayWorlds.Merge(plain, new MagServerStatusResponse { MinimumPlayers = new uint[] { 2, 2, 2, 2 } }, 2);
        Check(twelve.PlayersInGame.Length == 12 && twelve.MinimumPlayers.Length == 4, "A two-faction world widened the status");

        // Server status: a three-faction match names every team's faction and humans; pair fields are teams 0 and 1.
        var map = MagMatchProfile.ThreeFactions("synthetic-escalation", new byte[] { 1, 0, 2 }, 0, 96, 32, botFillTotal: 96,
            advertisedHumanCapacity: 32, advertisedHumanTeamCapacity: 16);
        var placement = new LocalDmeWorkerPlacement(true, false, true, new[] { map }, new MagMatchStartupPolicy(1, 32, new[] { 0, 0, 0 }),
            new[] { 0, 0, 0 }, map, new[] { 2, 1, 3 }, 6, new[] { 0, 0, 0 }, 0);
        var status = MagServerStatus.Describe("escalation", false, placement);
        Check(status.GameTypes.SequenceEqual(new[] { 4 }) && status.Match.Factions.SequenceEqual(new[] { 1, 0, 2 }) && status.Match.OwnerFaction == 0 &&
            status.Match.FactionHumans.SequenceEqual(new[] { 1, 2, 3 }) && status.Match.AttackingFaction == 1 && status.Match.DefendingFaction == 0 &&
            status.Match.AttackingHumans == 1 && status.Match.DefendingHumans == 2 && status.Match.Humans == 6 && status.Match.Bots == 90,
            "Three-faction match status lost a faction");
        string json = JsonSerializer.Serialize(MagServerStatus.Report("local-worlds", new[] { status }, new int[3], null, MagDmePortBudget.Unbounded(),
            null, null, DateTime.UnixEpoch, DateTime.UnixEpoch));
        Check(json.Contains("\"attacking_faction\":1,\"defending_faction\":0,") &&
            json.Contains("\"world_capacity\":96,\"factions\":[1,0,2],\"owner_faction\":0,\"faction_humans\":[1,2,3]}"), "Three-faction status JSON: " + json);
        var pair = new MagMatchProfile("synthetic-dom-1-2", 2, 1, 2, 64, 32);
        string pairJson = JsonSerializer.Serialize(MagServerStatus.Report("local-worlds", new[] { MagServerStatus.Describe("domination", false,
            new LocalDmeWorkerPlacement(true, false, true, new[] { pair }, new MagMatchStartupPolicy(1, 32, new[] { 0, 0 }), new[] { 0, 0 }, pair,
                new[] { 0, 1, 1 }, 2, new[] { 0, 0, 0 }, 0)) }, new int[3], null, MagDmePortBudget.Unbounded(), null, null, DateTime.UnixEpoch, DateTime.UnixEpoch));
        Check(pairJson.Contains("\"match\":{\"profile_id\":\"synthetic-dom-1-2\",\"game_type\":2,\"attacking_faction\":1,\"defending_faction\":2,\"humans\":2," +
            "\"attacking_humans\":1,\"defending_humans\":1,\"human_capacity\":32,\"human_limit\":32,\"bots\":0,\"bot_fill\":null,\"world_capacity\":64}}") &&
            !pairJson.Contains("factions"), "Two-faction status JSON changed: " + pairJson);
    }

    static byte[] EscalationHello(bool botFill, params string[] capabilities) => System.Text.Encoding.UTF8.GetBytes(
        "{\"v\":2,\"request_id\":\"synthetic\",\"ok\":true,\"error\":null,\"messages\":[],\"capabilities\":" + JsonSerializer.Serialize(capabilities) +
        ",\"match_profiles\":[{\"profile_id\":\"synthetic-escalation\",\"game_type\":4,\"factions\":[1,0,2],\"owner_faction\":0," +
        "\"maximum_players\":96,\"team_capacity\":32," + (botFill ? "\"bot_fill_total\":96," : "") + "\"human_capacity\":32,\"human_team_capacity\":16}]}");

    /// <summary>The live 2.12 Escalation join (kind 1, mask 0x2, value1 0, clientType 0, partyId 0) reaches the
    /// Escalation world when one is configured and queues there in its faction's row; it is refused at once while
    /// that world is down and refused by the main world (mode_not_current) when none is configured. A join by
    /// location (kind 2) is refused. Only the Escalation world serves three-faction profiles.</summary>
    public static void EscalationWorldRouting() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        int previousApp = settings.MagApplicationId;
        settings.MagApplicationId = 20231;
        try
        {
            var join = Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 71, Kind = 1, Value0 = 0x2, Value1 = 0, ClientType = 0, PartyId = 0 });
            Check(join is { Value: 4, Preference: 1, Value1: 0, ClientType: 0, PartyId: 0, TransactionId: 71 }, "Mask 0x2 is not Escalation (4)");
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
            uint valor = CreateFaction(store, "alpha", "Alpha", 0);
            uint sver = CreateFaction(store, "charlie", "Charlie", 2);
            var session = MakeSession(store, 20231, "alpha", valor);
            var replies = new List<MagPluginClientMessage>();

            // Not configured: the main world answers and refuses it, as the live check saw.
            var unconfigured = new MagLocalGameplayWorlds(new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store),
                ExtraWorldSettings.FromEnvironment(Env(V212Base()), 20231, 1793).Select(extra =>
                    new MagExtraWorldSpec(extra.GameType, extra.Mode.Name, () => throw new InvalidDataException("synthetic"))).ToArray(),
                20231, IPAddress.Loopback, 1793, null);
            Check(!unconfigured.ServesExtra(4), "Escalation was routed without its variables");
            unconfigured.QueueJoin(session, join, replies.Add, () => true);
            for (int i = 0; i < 100 && replies.Count == 0; i++) Thread.Sleep(20);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 71 }, "The main world did not refuse Escalation");
            unconfigured.DisposeAsync().AsTask().GetAwaiter().GetResult();

            // Configured but down: refused at once.
            var configured = ExtraWorldSettings.FromEnvironment(Env(V212Escalation()), 20231, 1793);
            var worlds = new MagLocalGameplayWorlds(new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store), configured.Select(extra =>
                    new MagExtraWorldSpec(extra.GameType, extra.Mode.Name, () => throw new InvalidDataException("synthetic"))).ToArray(),
                20231, IPAddress.Loopback, 1793, null);
            Check(worlds.ServesExtra(4) && worlds.ExtraGameTypes.SequenceEqual(new[] { 4 }), "Escalation world not configured alone");
            replies.Clear();
            worlds.QueueJoin(session, join, replies.Add, () => true);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 71 }, "An Escalation join for a down world was not refused at once");

            // An Escalation world is a 2.12 world only.
            try { _ = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, new LocalDmeHostOptions(20231, 4, 1, 32, new[] { 0, 0, 0 }, null,
                IPAddress.Loopback, 10073)); throw new Exception("A v1.0 Escalation world was created"); }
            catch (ArgumentException) { }
            // Only the Escalation world serves three-faction rows, and it serves only them.
            var initialize = typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!;
            Check(!GameplayBridgeResponseCodec.TryParse(EscalationHello(false, "match_profiles_v1", "world_capacity_v1"), "synthetic", true, out _),
                "Three-faction rows accepted without three_faction_profiles_v1");
            // Without bot fill no formation starts below one human per faction, so nothing here reaches a worker.
            Check(GameplayBridgeResponseCodec.TryParse(EscalationHello(false, "match_profiles_v1", "world_capacity_v1",
                GameplayMatchProfileCodec.ThreeFactionCapability), "synthetic", true, out var hello), "Escalation hello refused");
            Check(GameplayBridgeResponseCodec.TryParse(EscalationHello(true, "match_profiles_v1", "world_capacity_v1", "bot_fill_v1",
                GameplayMatchProfileCodec.ThreeFactionCapability), "synthetic", true, out var filledHello), "Bot-filled Escalation hello refused");
            var dominationOptions = ExtraWorldSettings.FromEnvironment(ExtraWorldMode.Domination, Env(V212Base()), 20231, 1793).Options(IPAddress.Loopback, 10073);
            var wrongWorld = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, dominationOptions);
            try { initialize.Invoke(wrongWorld, new object[] { hello }); throw new Exception("A Domination world accepted three-faction rows"); }
            catch (TargetInvocationException error) when (error.InnerException is IOException) { }
            var pairHello = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true, error = (string)null,
                messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1" }, match_profiles = new[] { new { profile_id = "synthetic-sab",
                    game_type = 0, attacking_faction = 0, defending_faction = 2, maximum_players = 64, team_capacity = 32 } } });
            Check(GameplayBridgeResponseCodec.TryParse(pairHello, "synthetic", true, out var pairs), "Pair hello refused");
            var options = configured[0].Options(IPAddress.Loopback, 10073);
            var pairWorld = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
            try { initialize.Invoke(pairWorld, new object[] { pairs }); throw new Exception("An Escalation world accepted pair rows"); }
            catch (TargetInvocationException error) when (error.InnerException is IOException) { }

            // Started: the join queues in the Escalation world, in Valor's row of lobby type 4.
            var escalation = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
            initialize.Invoke(escalation, new object[] { hello });
            Check(escalation.UsesFactionMatchmaking, "The Escalation profile was not kept");
            // configure_match names the per-faction minima in the map's slot order (Raven, Valor, S.V.E.R.).
            var startupFor = typeof(LocalDmeHost).GetMethod("StartupFor", HostInternals)!;
            var labWorld = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, new LocalDmeHostOptions(20231, 4, 1, 32, new[] { 1, 0, 2 },
                null, IPAddress.Loopback, 10073, worldCapacity: 256) { GameplayProtocol = 1793, PartialFactionPairs = true });
            initialize.Invoke(labWorld, new object[] { filledHello });
            var policy = (MagMatchStartupPolicy)startupFor.Invoke(labWorld, new object[] { filledHello.MatchProfiles[0] })!;
            Check(JsonSerializer.Serialize(policy.WithProfileMaximum(32).ConfigureRequest("synthetic", 20231, 1793)).Contains("\"minimum_players\":3,\"maximum_players\":32,\"minimum_players_per_team\":[0,1,2],\"protocol\":1793"),
                "configure_match minima not in the map's slot order");
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(escalation, new Server.Dme.Models.World(manager, 20231, 64));
            typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(escalation, true);
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(escalation, true);
            SetExtraHost(worlds, 4, escalation);
            Check(worlds.AdminGameplayHosts().Select(host => host.WorkerId).SequenceEqual(new[] { "gameplay", "escalation" }), "Escalation admin name is wrong");
            replies.Clear();
            worlds.QueueJoin(session, join, replies.Add, () => true);
            Check(!replies.Any(reply => reply is MagJoinGameResponse), "The Escalation join was refused");
            var queued = escalation.Status(1);
            Check(queued.QueueSizes.Length == 15 && queued.QueueSizes[12] == 1 && queued.QueueSizes.Sum(size => (int)size) == 1 &&
                Enumerable.Range(12, 3).All(slot => queued.QueueEnabled[slot]) && queued.QueueEnabled.Take(12).All(enabled => !enabled) &&
                queued.MinimumPlayers.Length == 5, "The Escalation join did not queue in Valor's row of type 4");
            var wire = Mag212LobbyTranslation.ToWire(queued, 32);
            Check(wire.Counters2[3] == 1 && wire.Counters2.Sum(n => (int)n) == 1 && wire.QueueControls[1].Flags.SequenceEqual(new[] { false, true, true, true }),
                "The Escalation queue is not in 2.12 slot 3");
            // A second faction queues in its own row; the queue notice carries both in 2.12 slots 3..5.
            var sverSession = MakeSession(store, 20231, "charlie", sver);
            var sverReplies = new List<MagPluginClientMessage>();
            worlds.QueueJoin(sverSession, Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 72, Kind = 1, Value0 = 0x2 }),
                sverReplies.Add, () => true);
            Check(escalation.Status(1).QueueSizes[14] == 1, "S.V.E.R. did not queue in its own row");
            for (int i = 0; i < 100 && !sverReplies.OfType<MagRetailJoinGameUpdate>().Any(); i++) Thread.Sleep(20);
            var notice = sverReplies.OfType<MagRetailJoinGameUpdate>().LastOrDefault();
            Check(notice != null && notice.QueueSizes.Length == 15 && Mag212LobbyTranslation.ToWire(notice).QueueSizes.Skip(3).Take(3).SequenceEqual(new uint[] { 1, 0, 1 }),
                "The queue notice did not carry the Escalation rows");
            // A join by location (kind 2) goes to the main world, which refuses it.
            replies.Clear();
            worlds.QueueJoin(session, Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 73, Kind = 2, Value0 = 0x2 }), replies.Add, () => true);
            for (int i = 0; i < 100 && replies.Count == 0; i++) Thread.Sleep(20);
            Check(replies.Count == 1 && replies[0] is MagJoinGameResponse { Result: 2, TransactionId: 73 }, "A kind 2 join was not refused");
            worlds.CancelQueuedJoin(session);
            worlds.CancelQueuedJoin(sverSession);
            Check(escalation.Status(1).QueueSizes.Sum(size => (int)size) == 0, "Cancel did not reach the Escalation world");
            foreach (var host in new[] { wrongWorld, pairWorld, labWorld }) host.DisposeAsync().AsTask().GetAwaiter().GetResult();
            worlds.DisposeAsync().AsTask().GetAwaiter().GetResult();
        }
        finally { settings.MagApplicationId = previousApp; }
    });

    static LocalDmeHostOptions Strict(LocalDmeHostOptions options) => new(options.ApplicationId, options.GameType,
        options.StartupPolicy.MinimumPlayers, options.StartupPolicy.MaximumPlayers, options.MinimumPlayersPerTeam.ToArray(),
        options.AllowedFactions.ToArray(), options.AdvertisedAddress, options.GameTcpPort, worldCapacity: options.WorldCapacity)
    { GameplayProtocol = options.GameplayProtocol };
}
