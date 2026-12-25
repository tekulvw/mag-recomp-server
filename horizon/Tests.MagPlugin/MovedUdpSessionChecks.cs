using System.Collections;
using System.Net;
using System.Net.Sockets;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using DotNetty.Common.Internal.Logging;
using RT.Common;
using RT.Models;
using RT.Models.MAG;
using Server.Dme;
using Server.Dme.Models;
using Server.Medius;
using DmeProgram = Server.Dme.Program;

// Ending the match session of a client whose UDP moved to another port for good: a real host and
// loopback UDP with invented accounts, IDs and payloads, and a clock the check moves.
internal static partial class LeadershipProgressionChecks
{
    sealed class MovedFixture : IAsyncDisposable
    {
        public LocalDmeHost Host;
        public FixtureBridge Bridge;
        public MagDmePortBudget Budget;
        public LocalCharacterStore Store;
        public UdpSourceChecks.CapturedLog Log = new();
        public long Now = 1_000_000;
        readonly UdpSourceChecks.FixtureTcpServer _tcp = new();
        ushort _scert = 40;

        public MagMlsSession Session(string account) => MakeSession(Store, UdpSourceChecks.App, account, Store.ReadForAccount(account).Single().Id);

        /// <summary>Admits an account and binds its TCP and UDP the way a client does.</summary>
        public async Task<(ClientObject Client, UdpClient Socket, JsonObject Reserve)> Play(MagMlsSession session)
        {
            Check((await BeginJoin(Host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Synthetic player was not admitted");
            var reserve = Bridge.Latest("reserve");
            var client = ConnectFixture(Host, reserve);
            (client.MediusVersion, client.ScertId) = (UdpSourceChecks.Version, ++_scert);
            _tcp.Add(client);
            // A port just seen free, so no other socket of this check holds it.
            using (var probe = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0)))
                DmeProgram.Settings.UDPPort = ((IPEndPoint)probe.Client.LocalEndPoint!).Port;
            await client.BeginUdp();
            client.Udp.Clock = () => Now;
            var socket = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
            await Send(client, socket, UdpSourceChecks.Wire(new RT_MSG_CLIENT_CONNECT_AUX_UDP
            {
                WorldId = (uint)client.DmeWorld.WorldId, ApplicationId = UdpSourceChecks.App, EndPoint = new IPEndPoint(IPAddress.Any, 0),
                PlayerId = (ushort)client.DmeId, ScertId = (ushort)client.ScertId
            }), () => client.RemoteUdpEndpoint != null);
            return (client, socket, reserve);
        }

        async Task Send(ClientObject client, UdpClient socket, byte[] datagram, Func<bool> done)
        {
            await socket.SendAsync(datagram, datagram.Length, new IPEndPoint(IPAddress.Loopback, client.UdpPort));
            await UdpSourceChecks.Until(client.Udp, done, "synthetic datagram was not read");
        }

        /// <summary>Sends one update a second from <paramref name="socket"/> for up to <paramref name="seconds"/>,
        /// as refused messages. Returns the seconds until the host marked the session for release, or null.</summary>
        public async Task<int?> Refuse(ClientObject client, UdpClient socket, int seconds, Func<int, Task> each = null)
        {
            for (int i = 1; i <= seconds; i++)
            {
                Now += 1_000;
                if (each != null) await each(i);
                long before = client.Udp.SourceDrops.Total;
                await Send(client, socket, UdpSourceChecks.Update((uint)i), () => client.Udp.SourceDrops.Total == before + 1);
                if (!Host.CanUse(client)) return i;
            }
            return null;
        }

        /// <summary>A keep-alive from the client's own source; the DME answers it, which shows it was read.</summary>
        public async Task KeepAlive(ClientObject client, UdpClient socket)
        {
            while (socket.Available > 0) await socket.ReceiveAsync();
            var echo = UdpSourceChecks.Wire(new RT_MSG_CLIENT_ECHO());
            await socket.SendAsync(echo, echo.Length, new IPEndPoint(IPAddress.Loopback, client.UdpPort));
            for (int i = 0; i < 500 && socket.Available == 0; i++)
            {
                await client.Udp.HandleIncomingMessages();
                await client.Udp.HandleOutgoingMessages();
                if (socket.Available == 0) await Task.Delay(10);
            }
            Check(socket.Available > 0, "Keep-alive was not answered");
        }

        public string[] Operations(JsonObject reserve) => Bridge.Requests.Where(r => r["reservation_id"]?.GetValue<string>() == reserve["reservation_id"]!.GetValue<string>())
            .Select(r => r["op"]!.GetValue<string>()).ToArray();

        public async ValueTask DisposeAsync()
        {
            Log.Enabled = false;
            await Host.DisposeAsync();
            await Bridge.DisposeAsync();
        }

        public static void Run(string directory, string[] capabilities, Func<MovedFixture, Task> test)
        {
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new PlainCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
            foreach (var (account, name) in new[] { ("alpha", "Alpha"), ("bravo", "Bravo") }) Create(store, account, name);
            RunAsync().GetAwaiter().GetResult();
            async Task RunAsync()
            {
                var medius = Server.Medius.Program.Settings;
                int app = medius.MagApplicationId;
                var (settings, tcp, plugins, sink, end) = (DmeProgram.Settings, DmeProgram.TcpServer, DmeProgram.Plugins, DmeProgram.LocalGameplay, DmeProgram.EndMovedUdpSessions);
                var rsa = Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey;
                try
                {
                    medius.MagApplicationId = UdpSourceChecks.App;
                    Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = new Server.Medius.Config.ServerSettings().DefaultKey;
                    DmeProgram.Settings = new Server.Dme.Config.ServerSettings();
                    DmeProgram.Plugins = new Server.Plugins.PluginsManager(directory);
                    await using var fixture = new MovedFixture { Store = store, Bridge = new FixtureBridge(capabilities), Budget = new MagDmePortBudget(10475, null) };
                    fixture.Host = new LocalDmeHost(fixture.Bridge.Client, store, fixture.Budget);
                    DmeProgram.TcpServer = fixture._tcp;
                    DmeProgram.LocalGameplay = fixture.Host;
                    InternalLoggerFactory.DefaultFactory.AddProvider(fixture.Log);
                    await MakeReady(fixture.Host, fixture.Bridge, UdpSourceChecks.App);
                    await test(fixture);
                }
                finally
                {
                    medius.MagApplicationId = app;
                    (DmeProgram.Settings, DmeProgram.TcpServer, DmeProgram.Plugins, DmeProgram.LocalGameplay, DmeProgram.EndMovedUdpSessions) = (settings, tcp, plugins, sink, end);
                    Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = rsa;
                }
            }
        }
    }

    /// <summary>The moved client is released as after a disconnect: the same worker requests, both transports
    /// closed, its port free, the other player untouched, and the same account admitted again at once.</summary>
    public static void MovedUdpSessionEnds() => WithDirectory(directory => MovedFixture.Run(directory, Array.Empty<string>(), async fixture =>
    {
        var host = fixture.Host;
        var (bravo, bravoSocket, bravoReserve) = await fixture.Play(fixture.Session("bravo"));
        using var keep = bravoSocket;
        var alphaSession = fixture.Session("alpha");

        // The yardstick: an ordinary disconnect of the same account.
        var (alpha, first, reserve) = await fixture.Play(alphaSession);
        first.Dispose();
        alpha.OnTcpDisconnected();
        await host.TickAsync();
        var ordinary = fixture.Operations(reserve);
        Check(ordinary.Count(op => op == "release") == 1 && fixture.Budget.InUse == 1 && !host.World.Clients.Values.Contains(alpha), "Ordinary disconnect was not released");

        UdpClient original;
        (alpha, original, reserve) = await fixture.Play(alphaSession);
        using var sent = original;
        using var moved = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
        var transport = alpha.Tcp;
        int? seconds = await fixture.Refuse(alpha, moved, 60);
        Check(seconds == UdpSourceDrops.MovedKnownSilentMs / 1_000, $"Moved client ended after {seconds?.ToString() ?? "no"} s");
        Check(transport.Active && !fixture.Operations(reserve).Contains("release"), "The session ended outside the world tick");
        // More packets before the tick change nothing.
        await fixture.Refuse(alpha, moved, 3);
        await host.TickAsync();

        Check(fixture.Operations(reserve).SequenceEqual(ordinary), "Worker saw another ending than a disconnect: " + string.Join(",", fixture.Operations(reserve)));
        Check(alpha.IsDestroyed && !transport.Active && alpha.Udp == null && !host.World.Clients.Values.Contains(alpha) && fixture.Budget.InUse == 1,
            "Moved client kept a transport, its seat or its port");
        Check(host.CanUse(bravo) && bravo.Tcp.Active && !fixture.Operations(bravoReserve).Contains("release"), "The other player was released too");

        var lines = fixture.Log.Lines(UdpSourceDrops.EndedLogPrefix);
        string player = Regex.Escape(bravo.ToString().Replace($"clientId:{bravo.DmeId}", $"clientId:{alpha.DmeId}"));
        Check(lines.Count == 1 && Regex.IsMatch(lines[0], $"^{Regex.Escape(UdpSourceDrops.EndedLogPrefix)} player={player} reason=udp_source_moved " +
            @"known_source_silent_ms=35000 new_source_ms=34000 address=same tcp=active$"), "Ended line: " + string.Join("\n", lines));
        Check(fixture.Log.Lines("Gameplay reservation released:").Count(line => line.EndsWith($" player={alpha.DmeId} reason=udp_source_moved")) == 1,
            "The release line lost its reason");

        // The same signed-in session joins again at once, on a fresh transport that works.
        var (again, socket, second) = await fixture.Play(alphaSession);
        using var rejoined = socket;
        Check(second["reservation_id"]!.GetValue<string>() != reserve["reservation_id"]!.GetValue<string>() && host.CanUse(again) && fixture.Budget.InUse == 2,
            "The account could not join again at once");
        await fixture.KeepAlive(again, socket);
    }));

    /// <summary>What keeps a session: a real source that still sends, the results screen, a TCP connection
    /// already gone (the ordinary release then runs) and the operator's switch.</summary>
    public static void MovedUdpSessionKept() => WithDirectory(directory => MovedFixture.Run(directory, new[] { "independent_match_cohorts_v1" }, async fixture =>
    {
        var host = fixture.Host;
        var (alpha, own, reserve) = await fixture.Play(fixture.Session("alpha"));
        using var original = own;
        using var forged = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));

        // The player sends only keep-alives, as while loading, and every second one is lost.
        Check(await fixture.Refuse(alpha, forged, 300, i => i % 30 == 0 ? fixture.KeepAlive(alpha, original) : Task.CompletedTask) == null,
            "Forged packets ended a player whose own source was still sending");

        DmeProgram.EndMovedUdpSessions = false;
        Check(await fixture.Refuse(alpha, forged, 120) == null && alpha.Tcp.Active, "A session was ended with the switch off");
        DmeProgram.EndMovedUdpSessions = true;

        var transport = alpha.Tcp;
        alpha.OnTcpConnected(null);
        Check(!host.EndMovedSession(alpha), "A client without TCP was ended as moved");
        alpha.OnTcpConnected(transport);

        RouteFixture(host, TerminalReply("synthetic-moved-round", reserve));
        Check(await fixture.Refuse(alpha, forged, 60) == null && host.CanUse(alpha), "A client on the results screen was ended");
        Check(fixture.Log.Lines(UdpSourceDrops.EndedLogPrefix).Count == 0, "An ended line without an ended session");
        Check(!host.EndMovedSession(null), "No client was ended");
    }));

    /// <summary>Both shared-DME owners pass the request to the world that holds the client.</summary>
    public static void MovedUdpSessionOwners() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, 0, async (main, worker, session) =>
        {
            var worlds = IntentWorlds(main, WaitingLocalWorld(store, main.World.Manager, 1), 1);
            try
            {
                Check((await BeginJoin(main, session).WaitAsync(AdmissionTimeout)).Result == 0, "Local-world admission failed");
                var client = main.World.Clients.Single().Value;
                Check(!worlds.EndMovedSession(client), "A client that never connected was ended as moved");
                Check(main.TryBind(client, new RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP { AppId = 20231, ARG1 = (uint)main.World.WorldId,
                    SessionKey = client.SessionKey, AccessToken = client.Token }), "Local-world client could not bind");
                client.OnTcpConnected(new DotNetty.Transport.Channels.Embedded.EmbeddedChannel());
                client.OnConnectionCompleted();
                Check(worlds.EndMovedSession(client) && !worlds.CanUse(client) && !worlds.EndMovedSession(client), "Local worlds did not end the moved session once");
            }
            finally { await worlds.DisposeAsync(); }
        }).GetAwaiter().GetResult();

        int app = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try { Registry().GetAwaiter().GetResult(); }
        finally { Server.Medius.Program.Settings.MagApplicationId = app; }
        async Task Registry()
        {
            var players = new LocalCharacterStore(Path.Combine(directory, "registry.json"));
            foreach (var (account, faction) in new[] { ("alpha", (byte)0), ("bravo", (byte)1) })
                Check(players.CreateForAccount(new MagCreateCharacterRequest { AccountName = account, Faction = faction, UniverseId = 26, NpId = new byte[36] },
                    account).Result == MagNetResult.Success, "Synthetic registry character creation failed");
            await using var worker = new RegistryWorker("first");
            var config = new JsonObject { ["format"] = "mag_world_registry_v1", ["application_id"] = 20231, ["client_address"] = "192.0.2.9", ["client_tcp_port"] = 12073,
                ["workers"] = new JsonArray(new JsonObject { ["worker_id"] = "first", ["worker_host"] = "127.0.0.1", ["worker_port"] = worker.Port,
                    ["minimum_players"] = 2, ["maximum_players"] = 4, ["minimum_players_per_team"] = new JsonArray(1, 1), ["draining"] = false }) };
            await using var registry = new MagWorldRegistry(MagWorldRegistryConfig.Parse(config.ToJsonString()), players);
            await registry.InitializeAsync();
            var host = RegistryHost(registry, "first");
            var sessions = new[] { "alpha", "bravo" }.ToDictionary(a => a, a => MakeSession(players, 20231, a, players.ReadForAccount(a).Single().Id));
            int transaction = 0;
            Task<MagJoinGameResponse> Queue(string account)
            {
                var completion = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                registry.QueueJoin(sessions[account], new MagRetailJoinGameRequest { TransactionId = ++transaction, Preference = 1, Value = 2 },
                    m => { if (m is MagJoinGameResponse r) completion.TrySetResult(r); }, () => true);
                return completion.Task;
            }
            async Task Until(Func<bool> condition)
            {
                using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
                while (!condition()) { await registry.TickAsync(); await Task.Delay(10, deadline.Token); }
            }
            var joins = new[] { Queue("alpha"), Queue("bravo") };
            await Until(() => joins.All(join => join.IsCompleted));
            Check(joins.All(join => join.Result.Result == 0), "Registry players were not admitted");
            var clients = worker.Reservations.ToDictionary(r => r["account_id"]!.GetValue<uint>(), r => ConnectFixture(host, r));
            var alpha = clients[players.ReadForAccount("alpha").Single().Id];
            var bravo = clients[players.ReadForAccount("bravo").Single().Id];
            Check(registry.EndMovedSession(alpha) && !registry.EndMovedSession(alpha), "The registry did not end the moved session once");
            await Until(() => host.GetAccountOwnership("alpha") == LocalDmeAccountOwnership.None);
            Check(alpha.IsDestroyed && host.CanUse(bravo) && !registry.EndMovedSession(alpha), "The registry released another player or kept the moved one");
            var rejoin = Queue("alpha");
            await Until(() => rejoin.IsCompleted);
            Check((await rejoin).Result == 0, "The account could not rejoin its registry world");
        }
    });

    public static void MovedUdpSessionSwitch()
    {
        bool On(string value) => MagV212Switch.OnUnlessZero(Server.Medius.Program.EndMovedUdpSessionsVariable, name => name == "MAG_DME_END_MOVED_SESSIONS" ? value : null);
        Check(DmeProgram.EndMovedUdpSessions && On(null) && On("") && On("1") && !On("0"), "The moved-session switch is not on unless 0");
        try { On("off"); }
        catch (InvalidDataException) { return; }
        throw new Exception("An unknown moved-session switch value was accepted");
    }
}
