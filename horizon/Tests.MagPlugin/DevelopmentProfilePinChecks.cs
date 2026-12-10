using System.IO;
using System.Net;
using System.Reflection;
using System.Text.Json;
using Server.Medius;

// The 2.12 development profile pin. Invented profile ids, worlds and queues; no worker process,
// game data or network service.
internal static partial class LeadershipProgressionChecks
{
    static readonly string[] PinWorlds = { MagDevelopmentProfilePins.MainWorld, "domination", "acquisition" };

    static Dictionary<string, string> PinBase(string pins) => new()
    {
        ["MAG_LOCAL_DME"] = "1", [MagRetail212CharacterProfile.LocalGameplayVariable] = "1",
        [MagDevelopmentProfilePins.Variable] = pins,
    };

    public static void DevelopmentProfilePinSettings()
    {
        // Unset or empty: off, and never refuses startup anywhere.
        foreach (var off in new Dictionary<string, string>[] { new(), new() { [MagDevelopmentProfilePins.Variable] = "", [MagDevelopmentProfilePins.FileVariable] = "" } })
        {
            MagDevelopmentProfilePins.CheckStartup(Env(off), 20000, 1740);
            Check(MagDevelopmentProfilePins.FromEnvironment(Env(off), 20231, 1793, PinWorlds) == null, "An unset pin was enabled");
        }

        var pins = MagDevelopmentProfilePins.FromEnvironment(Env(PinBase(" Sabotage=mode0-attack1-defend0 , domination=mag_canal_final-SVER")),
            20231, 1793, PinWorlds);
        Check(pins.For("main") == "mode0-attack1-defend0" && pins.For("domination") == "mag_canal_final-SVER" && pins.For("acquisition") == null,
            "Pins were not parsed per world");
        Check(pins.Describe().Contains("main=mode0-attack1-defend0") && pins.Describe().Contains(MagDevelopmentProfilePins.Variable),
            "The pin description lost a world or its source");

        void Refused(Dictionary<string, string> env, int application = 20231, uint protocol = 1793)
        {
            try { MagDevelopmentProfilePins.FromEnvironment(Env(env), application, protocol, PinWorlds); throw new Exception("Invalid pin settings were accepted"); }
            catch (InvalidDataException) { }
        }
        // Malformed lists, unknown or repeated worlds, worlds not configured here.
        foreach (var bad in new[] { "main", "main=", "=x", "main=a b", "main=a=b", "main=a,sabotage=b", "escalation=x", "shadow=x", "main=x,,domination" })
            Refused(PinBase(bad));
        // Only a local 2.12 world: not with a registry, without the local DME or 2.12 gameplay, or on v1.0.
        var registry = PinBase("main=x"); registry["MAG_WORLD_REGISTRY"] = "/synthetic/registry.json"; Refused(registry);
        var remote = PinBase("main=x"); remote.Remove("MAG_LOCAL_DME"); Refused(remote);
        var noGameplay = PinBase("main=x"); noGameplay.Remove(MagRetail212CharacterProfile.LocalGameplayVariable); Refused(noGameplay);
        Refused(PinBase("main=x"), 20000, 1740);
        var both = PinBase("main=x"); both[MagDevelopmentProfilePins.FileVariable] = "/synthetic/pins"; Refused(both);
        try { MagDevelopmentProfilePins.CheckStartup(Env(registry), 20231, 1793); throw new Exception("A registry pin passed startup"); }
        catch (InvalidDataException) { }
    }

    public static void DevelopmentProfilePinSelection()
    {
        static MagMatchProfile Row(string id, byte attacker, byte defender) =>
            new(id, 0, attacker, defender, 16, 8, BotFillTotal: 16);
        var rows = new[] { Row("valor-sver-a", 0, 2), Row("raven-sver-a", 1, 2), Row("valor-sver-b", 0, 2), Row("raven-sver-b", 1, 2) };
        var valor = new[] { new MagQueuedHuman("valor", 0, 0, 1) };
        MagFactionSelection Pick(MagQueuedHuman[] queue, string pin, Func<int, int> draw) =>
            MagFactionMatchmaking.Select(queue, rows, 1, 64, new[] { 0, 0 }, draw, preferQueuedOpponent: true, pinnedProfileId: pin);

        // Unset: the ordinary choice (the first row of the drawn orientation), whatever the draw.
        Check(Pick(valor, null, _ => 0).Profile.ProfileId == "valor-sver-a", "An unset pin changed selection");
        // Pinned: the pinned row, whatever the draw, and no draw is spent.
        foreach (var draw in new Func<int, int>[] { _ => 0, n => n - 1 })
            Check(Pick(valor, "valor-sver-b", draw).Profile.ProfileId == "valor-sver-b", "A pinned row serving the oldest faction was not formed");
        Check(Pick(valor, "valor-sver-b", _ => throw new Exception("A pinned formation drew at random")).Players.Single().TicketId == "valor",
            "A pinned formation lost its human");
        // Faction mismatch: a Valor human cannot form the Raven row; ordinary selection applies.
        Check(Pick(valor, "raven-sver-b", _ => 0).Profile.ProfileId == "valor-sver-a", "A pin not serving the oldest faction was formed");
        // A pin that cannot form now (a human-only row needing both sides) falls back too.
        var humanOnly = rows.Select(row => row.ProfileId == "valor-sver-b" ? row with { BotFillTotal = null } : row).ToArray();
        Check(MagFactionMatchmaking.Select(valor, humanOnly, 1, 64, new[] { 0, 0 }, _ => 0, true, "valor-sver-b").Profile.ProfileId == "valor-sver-a",
            "A pin that cannot form yet blocked the ordinary choice");
        // An unknown id here is simply not a candidate (the host refuses it before it reaches selection).
        Check(Pick(valor, "invented-unknown", _ => 0).Profile.ProfileId == "valor-sver-a", "An unknown pin changed selection");
    }

    public static void DevelopmentProfilePinHost() => WithDirectory(directory =>
    {
        var options = new ExtraWorldSettings(ExtraWorldMode.Acquisition, "synthetic-acquisition", 31000, 1, 32, 256).Options(IPAddress.Loopback, 10073);
        var rows = new[] { "acq-valor-raven", "acq-raven-sver" };
        object Row(string id, int attacker, int defender) => new { profile_id = id, game_type = 1, attacking_faction = attacker,
            defending_faction = defender, maximum_players = 16, team_capacity = 8, bot_fill_total = 16 };
        void Initialize(LocalDmeHost host)
        {
            var bytes = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true, error = (string)null,
                messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1", "bot_fill_v1" },
                match_profiles = new[] { Row(rows[0], 0, 1), Row(rows[1], 1, 2) } });
            Check(GameplayBridgeResponseCodec.TryParse(bytes, "synthetic", true, out var hello), "Synthetic Acquisition hello was invalid");
            typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { hello });
            typeof(LocalDmeHost).GetMethod("CheckDevelopmentProfilePin", HostInternals)!.Invoke(host, Array.Empty<object>());
        }
        string Pin(LocalDmeHost host) => (string)typeof(LocalDmeHost).GetMethod("DevelopmentProfilePin", HostInternals)!.Invoke(host, Array.Empty<object>());
        void WithHost(MagDevelopmentProfilePins pins, Action<LocalDmeHost> test)
        {
            var store = new LocalCharacterStore(Path.Combine(directory, Guid.NewGuid().ToString("N") + ".json"), new IntentFixtureCommitter());
            var host = new LocalDmeHost(new GameplayBridge("127.0.0.1", 9), store, options);
            try { host.PinDevelopmentProfiles(pins, "acquisition"); test(host); }
            finally { host.DisposeAsync().AsTask().GetAwaiter().GetResult(); }
        }
        MagDevelopmentProfilePins Fixed(string value) =>
            MagDevelopmentProfilePins.FromEnvironment(Env(PinBase(value)), 20231, 1793, PinWorlds);

        // Unset: no pin anywhere.
        WithHost(null, host => { Initialize(host); Check(Pin(host) == null, "An unpinned world reported a pin"); });
        // An offered profile is accepted and pinned; another world's pin does not apply here.
        WithHost(Fixed("acquisition=acq-raven-sver"), host => { Initialize(host); Check(Pin(host) == "acq-raven-sver", "The offered pin was lost"); });
        WithHost(Fixed("main=acq-raven-sver"), host => { Initialize(host); Check(Pin(host) == null, "Another world's pin applied"); });
        // A profile the worker does not offer refuses the world's start.
        WithHost(Fixed("acquisition=mode1-attack2-defend0"), host =>
        {
            try { Initialize(host); throw new Exception("An unknown pinned profile was accepted"); }
            catch (TargetInvocationException e) when (e.InnerException is IOException) { }
        });

        // The pin file is read again when it changes, without a restart.
        string path = Path.Combine(directory, "dev-pin-profiles");
        var fileEnv = PinBase(null); fileEnv.Remove(MagDevelopmentProfilePins.Variable);
        fileEnv[MagDevelopmentProfilePins.FileVariable] = path;
        var errors = new List<string>();
        var filePins = MagDevelopmentProfilePins.FromEnvironment(Env(fileEnv), 20231, 1793, PinWorlds, error: errors.Add);
        Check(filePins.For("acquisition") == null, "A missing pin file pinned a profile");
        void Write(string text, int second)
        {
            File.WriteAllText(path, text);
            File.SetLastWriteTimeUtc(path, new DateTime(2026, 1, 1, 0, 0, second, DateTimeKind.Utc));
        }
        WithHost(filePins, host =>
        {
            Initialize(host);
            Write("# synthetic\nacquisition=acq-valor-raven\n", 1);
            Check(Pin(host) == "acq-valor-raven", "A new pin file was not read");
            Write("acquisition = acq-raven-sver # changed\n", 2);
            Check(Pin(host) == "acq-raven-sver", "A changed pin file was not read again");
            // Changed to a profile this world does not offer: logged once by the host, nothing pinned.
            Write("acquisition=invented-unknown", 3);
            Check(Pin(host) == null && Pin(host) == null, "An unknown pin from the file was used");
            // Invalid content: logged, nothing pinned until fixed.
            Write("acquisition", 4);
            Check(Pin(host) == null && errors.Count == 1, "An invalid pin file was used or not reported once");
            Write("acquisition=acq-valor-raven", 5);
            Check(Pin(host) == "acq-valor-raven", "A fixed pin file was not read again");
            File.Delete(path);
            Check(Pin(host) == null, "A removed pin file still pinned a profile");
        });
        // An invalid pin file refuses startup.
        Write("domination=x,domination=y", 6);
        try { MagDevelopmentProfilePins.FromEnvironment(Env(fileEnv), 20231, 1793, PinWorlds); throw new Exception("An invalid pin file passed startup"); }
        catch (InvalidDataException) { }
        // A pin set after the world started is refused.
        WithHost(null, host =>
        {
            typeof(LocalDmeHost).GetField("_started", HostInternals)!.SetValue(host, true);
            try { host.PinDevelopmentProfiles(filePins, "acquisition"); throw new Exception("A pin was set on a started world"); }
            catch (InvalidOperationException) { }
            typeof(LocalDmeHost).GetField("_started", HostInternals)!.SetValue(host, false);
        });
    });
}
