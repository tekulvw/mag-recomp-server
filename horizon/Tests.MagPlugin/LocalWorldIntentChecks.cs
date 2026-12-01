using System.Collections.Concurrent;
using System.Net;
using System.Text.Json;
using System.Text.Json.Nodes;
using RT.Models;
using RT.Models.MAG;
using Server.Medius;

// Invented worlds and authenticated sessions; real admission and DME allocation,
// with no listeners except the synthetic loopback gameplay worker.
internal static partial class LeadershipProgressionChecks
{
    sealed class IntentFixtureCommitter : ICharacterStoreCommitter
    { public void WriteAtomically(string path, byte[] contents) => File.WriteAllBytes(path, contents); }

    public static void LocalWorldIntentReplacesOtherModes() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        uint character = CreateFaction(store, "alpha", "Alpha", 0);
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
        var main = WaitingLocalWorld(store, manager, 0);
        var extra = WaitingLocalWorld(store, manager, 2);
        var worlds = IntentWorlds(main, extra);
        try
        {
            var session = MakeSession(store, 20231, "alpha", character);
            var replacementSession = MakeSession(store, 20231, "alpha", character);
            worlds.QueueJoin(session, Join(0, 101), _ => { }, () => true);
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 1, "Initial mode did not queue");
            worlds.QueueJoin(replacementSession, Join(2, 102), _ => { }, () => true);
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 0 && extra.Status(1).QueueSizes.Sum(n => (int)n) == 1,
                "Switching modes for one account kept the old world's ticket");
            worlds.CancelQueuedJoin(session);
            Check(extra.Status(1).QueueSizes.Sum(n => (int)n) == 1, "An old session cancelled its replacement's intent");
            worlds.CancelQueuedJoin(replacementSession);
            Check(extra.Status(1).QueueSizes.Sum(n => (int)n) == 0, "Current cancellation retained a ticket");
        }
        finally { worlds.DisposeAsync().AsTask().GetAwaiter().GetResult(); Server.Medius.Program.Settings.MagApplicationId = previousApp; }
    });

    public static void LocalWorldStaleInsertionCannotReplaceCurrentTicket() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        uint character = CreateFaction(store, "alpha", "Alpha", 0);
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
        var main = WaitingLocalWorld(store, manager, 0);
        var extra = WaitingLocalWorld(store, manager, 2);
        var worlds = IntentWorlds(main, extra);
        using var entered = new ManualResetEventSlim();
        using var resume = new ManualResetEventSlim();
        Task stale = Task.CompletedTask;
        try
        {
            var first = MakeSession(store, 20231, "alpha", character);
            var second = MakeSession(store, 20231, "alpha", character);
            int connectedCalls = 0;
            stale = Task.Run(() => worlds.QueueJoin(first, Join(0, 150), _ => { }, () =>
            {
                // The wrapper has already observed this intent as current. Stop
                // its first host-side validation before it returns to the host,
                // so another session can install a ticket before A reaches Put.
                if (Interlocked.Increment(ref connectedCalls) == 1)
                {
                    entered.Set();
                    if (!resume.Wait(AdmissionTimeout)) throw new Exception("Synthetic stale validation was not resumed");
                }
                return true;
            }));
            Check(entered.Wait(AdmissionTimeout), "Initial join did not reach its connection check");
            worlds.QueueJoin(second, Join(0, 151), _ => { }, () => true);
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 1, "Replacement was not queued before the stale join resumed");
            resume.Set();
            stale.WaitAsync(AdmissionTimeout).GetAwaiter().GetResult();
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 1,
                "A stale host insertion overwrote the newer session's ticket");
            worlds.CancelQueuedJoin(first);
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 1, "Stale cancellation removed the replacement ticket");
            worlds.CancelQueuedJoin(second);
            Check(main.Status(1).QueueSizes.Sum(n => (int)n) == 0, "Replacement ticket could not be cancelled by its owner");
        }
        finally
        {
            resume.Set();
            try { stale.WaitAsync(AdmissionTimeout).GetAwaiter().GetResult(); }
            finally { worlds.DisposeAsync().AsTask().GetAwaiter().GetResult(); Server.Medius.Program.Settings.MagApplicationId = previousApp; }
        }
    });

    public static void LocalWorldUnansweredDirectJoinFailsWithoutRequeue() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, int.MaxValue, async (main, worker, session) =>
        {
            var extra = WaitingLocalWorld(store, main.World.Manager, 1);
            await using var worlds = IntentWorlds(main, extra, 1);
            var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
            worlds.QueueJoin(session, Join((uint)Server.Medius.Program.Settings.MagGameType, 152), message =>
            { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); }, () => true);
            var response = await reply.Task.WaitAsync(TimeSpan.FromSeconds(10));
            Check(response.Result == 2, $"An exhausted direct fallback claimed it could requeue: result={response.Result}");
            var calls = worker.Calls();
            var reserves = calls.Where(call => call.Op == "reserve").Select(call => call.ReservationId).ToArray();
            Check(reserves.Length == FastAdmission.Attempts && reserves.Distinct().Count() == reserves.Length &&
                reserves.All(id => calls.Any(call => call.Op == "release" && call.ReservationId == id)),
                "The direct fallback did not exhaust and release its bounded admission attempts");
            Check(main.World.Clients.IsEmpty && worlds.Status(1).QueueSizes.Sum(n => (int)n) == 0,
                "The failed direct fallback retained a seat or a queue ticket");
        }).GetAwaiter().GetResult();
    });

    public static void LocalWorldClaimWinsAgainstBlockedReplacement() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, 0, async (main, worker, session) =>
        {
            var extra = WaitingLocalWorld(store, main.World.Manager, 1);
            await using var worlds = IntentWorlds(main, extra, 1);
            var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
            worlds.QueueJoin(session, Join((uint)Server.Medius.Program.Settings.MagGameType, 153), message =>
            { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); }, () => true);
            Check((await reply.Task.WaitAsync(AdmissionTimeout)).Result == 0, "Initial offer failed");
            var intents = (System.Collections.IDictionary)typeof(MagLocalGameplayWorlds).GetField("_joinIntents", HostInternals)!.GetValue(worlds)!;
            await worlds.TickAsync();
            Check(intents.Count == 1, "Maintenance forgot an outstanding unclaimed offer");
            var client = main.World.Clients.Single().Value;
            var replacement = MakeSession(store, 20231, "alpha", 1);
            var replies = new ConcurrentQueue<MagPluginClientMessage>();
            var finished = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            using var entered = new ManualResetEventSlim();
            var replacing = new Thread(() =>
            {
                try { entered.Set(); worlds.QueueJoin(replacement, Join(1, 154), replies.Enqueue, () => true); finished.SetResult(); }
                catch (Exception error) { finished.SetException(error); }
            });
            var gate = typeof(MagLocalGameplayWorlds).GetField("_gate", HostInternals)!.GetValue(worlds)!;
            // In the old implementation the replacement reads Main's claimed
            // state first, then waits here while discovering the extra worlds.
            // The claim wins while that replacement is stopped at the gate.
            lock (gate)
            {
                replacing.Start();
                Check(entered.Wait(AdmissionTimeout) && SpinWait.SpinUntil(
                    () => (replacing.ThreadState & System.Threading.ThreadState.WaitSleepJoin) != 0, AdmissionTimeout),
                    "Replacement did not reach the held ownership gate");
                Check(worlds.TryBind(client, new RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP { AppId = 20231, ARG1 = (uint)main.World.WorldId,
                    SessionKey = client.SessionKey, AccessToken = client.Token }), "Current offer could not claim its human");
            }
            Check(intents.Count == 0, "A completed claim retained its MLS session intent");
            await finished.Task.WaitAsync(AdmissionTimeout);
            Check(replacing.Join(AdmissionTimeout), "Replacement thread did not finish");
            Check(replies.OfType<MagJoinGameResponse>().SingleOrDefault()?.Result == 6 &&
                extra.Status(1).QueueSizes.Sum(n => (int)n) == 0 && worlds.CanUse(client),
                "A replacement passed an earlier claimed check and queued a second human after the claim won");
        }).GetAwaiter().GetResult();
    });

    public static void LocalWorldPrunesDisconnectedAndRejectedIntents() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        uint character = CreateFaction(store, "alpha", "Alpha", 0);
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
        var main = WaitingLocalWorld(store, manager, 0);
        var extra = WaitingLocalWorld(store, manager, 2);
        var worlds = IntentWorlds(main, extra);
        var intents = (System.Collections.IDictionary)typeof(MagLocalGameplayWorlds).GetField("_joinIntents", HostInternals)!.GetValue(worlds)!;
        try
        {
            bool connected = true;
            var session = MakeSession(store, 20231, "alpha", character);
            worlds.QueueJoin(session, Join(0, 155), _ => { }, () => connected);
            Check(intents.Count == 1 && main.Status(1).QueueSizes.Sum(n => (int)n) == 1, "Connected pending intent was not retained");
            worlds.TickAsync().GetAwaiter().GetResult();
            Check(intents.Count == 1, "Maintenance removed a still-connected pending intent");
            connected = false;
            worlds.TickAsync().GetAwaiter().GetResult();
            Check(intents.Count == 0 && main.Status(1).QueueSizes.Sum(n => (int)n) == 0,
                "Disconnected MLS intent kept its session reference or queue ticket after maintenance");
            for (int index = 0; index < 8; index++)
            {
                string account = "test" + index;
                uint id = CreateFaction(store, account, "Test" + index, 0);
                var rejected = MakeSession(store, 20231, account, id);
                var replies = new List<MagPluginClientMessage>();
                worlds.QueueJoin(rejected, new MagRetailJoinGameRequest { Preference = 2, Value = 0, TransactionId = 160 + index }, replies.Add, () => true);
                Check(replies.OfType<MagJoinGameResponse>().SingleOrDefault()?.Result == 2, "Unsupported request was not refused");
                worlds.TickAsync().GetAwaiter().GetResult();
                Check(intents.Count == 0, "A refused join retained its account and MLS session after maintenance");
            }
        }
        finally { worlds.DisposeAsync().AsTask().GetAwaiter().GetResult(); Server.Medius.Program.Settings.MagApplicationId = previousApp; }
    });

    public static void LocalWorldDirectAllocationIsFenced() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, 0, async (main, worker, session) =>
        {
            var extra = WaitingLocalWorld(store, main.World.Manager, 1);
            var worlds = IntentWorlds(main, extra, 1);
            try
            {
                foreach (bool replace in new[] { false, true })
                {
                    var replies = new ConcurrentQueue<MagPluginClientMessage>();
                    worlds.QueueJoin(session, Join((uint)Server.Medius.Program.Settings.MagGameType, replace ? 111 : 110), replies.Enqueue, () => true);
                    var admission = (SemaphoreSlim)typeof(LocalDmeHost).GetField("_admission", HostInternals)!.GetValue(main)!;
                    // QueueJoin runs synchronously through the allocator's first await.
                    // The held admission gate and empty world establish the pre-insert race;
                    // waiting on that gate below establishes completion, without timed sleeps.
                    Check(admission.CurrentCount == 0 && main.World.Clients.IsEmpty, "Join did not pause before allocation inserted its client");
                    if (replace) worlds.QueueJoin(session, Join(1, 112), _ => { }, () => true);
                    else worlds.CancelQueuedJoin(session);
                    await admission.WaitAsync(AdmissionTimeout);
                    admission.Release();
                    Check(main.World.Clients.IsEmpty && !worker.Calls().Any(call => call.Op == "reserve"),
                        replace ? "A replaced direct join still allocated and reserved" : "A cancelled direct join still allocated and reserved");
                    Check(!replies.OfType<MagJoinGameResponse>().Any(), "A stale direct join sent a response");
                    worlds.CancelQueuedJoin(session);
                }
            }
            finally { await worlds.DisposeAsync(); }
        }).GetAwaiter().GetResult();
    });

    public static void LocalWorldRejectsUnregisteredAllocation() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, 0, async (host, worker, session) =>
        {
            var manager = host.World.Manager;
            var existingWorld = new Server.Dme.Models.World(manager, 20231, 8);
            var existing = new Server.Dme.Models.ClientObject(session.SessionKey, existingWorld, 0);
            manager.AddClient(existing);
            try
            {
                var reply = await BeginJoin(host, session).WaitAsync(AdmissionTimeout);
                Check(reply.Result != 0, "A local world admitted a client absent from the shared manager maps");
                Check(!worker.Calls().Any(call => call.Op == "reserve") && host.World.Clients.IsEmpty,
                    "An unregistered local allocation reached gameplay or kept its seat");
                Check(manager.GetClientBySessionKey(session.SessionKey) == existing && manager.GetClientByAccessToken(existing.Token) == existing,
                    "Collision cleanup removed the existing human's shared mapping");
            }
            finally { manager.RemoveClient(existing); await existing.Stop(); }
        }).GetAwaiter().GetResult();
    });

    public static void LocalWorldPreservesClaimedHuman() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        WithSilentWorker(store, 0, async (main, worker, session) =>
        {
            var extra = WaitingLocalWorld(store, main.World.Manager, 1);
            var worlds = IntentWorlds(main, extra, 1);
            try
            {
                var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                worlds.QueueJoin(session, Join((uint)Server.Medius.Program.Settings.MagGameType, 120), message =>
                { if (message is MagJoinGameResponse join) reply.TrySetResult(join); }, () => true);
                Check((await reply.Task.WaitAsync(AdmissionTimeout)).Result == 0, "Initial human admission failed");
                var client = main.World.Clients.Single().Value;
                Check(worlds.TryBind(client, new RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP { AppId = 20231, ARG1 = (uint)main.World.WorldId,
                    SessionKey = client.SessionKey, AccessToken = client.Token }), "Human could not claim its admission");
                var replacement = MakeSession(store, 20231, "alpha", 1);
                var replies = new List<MagPluginClientMessage>();
                worlds.QueueJoin(replacement, Join(1, 121), replies.Add, () => true);
                worlds.CancelQueuedJoin(replacement);
                Check(replies.OfType<MagJoinGameResponse>().SingleOrDefault()?.Result == 6 &&
                    extra.Status(1).QueueSizes.Sum(n => (int)n) == 0, "A claimed human queued a second local-world admission");
                worlds.CancelQueuedJoin(session);
                Check(worlds.CanUse(client) && main.World.Manager.GetClientBySessionKey(client.SessionKey) == client &&
                    !worker.Calls().Any(call => call.Op == "release"), "A mode switch or cancellation removed a claimed human");
            }
            finally { await worlds.DisposeAsync(); }
        }).GetAwaiter().GetResult();
    });

    public static void LocalWorldSwitchFencesQueuedAcknowledgement() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        uint alpha = CreateFaction(store, "alpha", "Alpha", 0), charlie = CreateFaction(store, "charlie", "Charlie", 2);
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try
        {
            async Task Run()
            {
                var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                var proceed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                var released = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                int reserves = 0;
                await using var worker = new FixtureBridge(Array.Empty<string>())
                {
                    CustomizeReply = (request, response) =>
                    {
                        if (request["op"]!.GetValue<string>() == "select_match_profile")
                            response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone(),
                                ["profile_id"] = "synthetic-pair-0", ["game_type"] = 0, ["attacking_faction"] = 0, ["defending_faction"] = 2 };
                        return response;
                    },
                    BeforeReply = async request =>
                    {
                        string op = request["op"]!.GetValue<string>();
                        if (op == "reserve" && Interlocked.Increment(ref reserves) == 1)
                        { entered.TrySetResult(); await proceed.Task; }
                        if (op == "release") released.TrySetResult();
                    }
                };
                var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
                var main = WaitingLocalWorld(store, manager, 0, worker.Client);
                var extra = WaitingLocalWorld(store, manager, 2);
                await using var worlds = IntentWorlds(main, extra);
                var session = MakeSession(store, 20231, "alpha", alpha);
                var opponent = MakeSession(store, 20231, "charlie", charlie);
                var replies = new ConcurrentQueue<MagPluginClientMessage>();
                worlds.QueueJoin(session, Join(0, 130), replies.Enqueue, () => true);
                worlds.QueueJoin(opponent, Join(0, 131), _ => { }, () => true);
                try
                {
                    await entered.Task.WaitAsync(AdmissionTimeout);
                    worlds.QueueJoin(session, Join(2, 132), _ => { }, () => true);
                }
                finally { proceed.TrySetResult(); }
                await ((Task)typeof(LocalDmeHost).GetField("_matchmakingWorker", HostInternals)!.GetValue(main)!).WaitAsync(AdmissionTimeout);
                await released.Task.WaitAsync(AdmissionTimeout);
                Check(!replies.OfType<MagJoinGameResponse>().Any(reply => reply.Result == 0), "A replaced queued admission sent its late successful descriptor");
                Check(!main.World.Clients.Values.Any(client => client.SessionKey == session.SessionKey) &&
                    extra.Status(1).QueueSizes.Sum(n => (int)n) == 1, "A replaced queued admission kept its old DME seat or lost the new intent");
            }
            Run().GetAwaiter().GetResult();
        }
        finally { Server.Medius.Program.Settings.MagApplicationId = previousApp; }
    });

    static MagLocalGameplayWorlds IntentWorlds(LocalDmeHost main, LocalDmeHost extra, int extraMode = 2)
    {
        var worlds = new MagLocalGameplayWorlds(main, extraMode, () => throw new InvalidDataException("synthetic"),
            20231, IPAddress.Loopback, 1793, null);
        SetExtraHost(worlds, extraMode, extra);
        return worlds;
    }

    static LocalDmeHost WaitingLocalWorld(LocalCharacterStore store, Server.Dme.MediusManager manager, int mode, GameplayBridge bridge = null)
    {
        var host = new LocalDmeHost(bridge ?? new GameplayBridge("127.0.0.1", 9), store,
            new LocalDmeHostOptions(20231, mode, 2, 8, new[] { 1, 1 }, null, IPAddress.Loopback, 10073)
            { GameplayProtocol = 1793, PartialFactionPairs = true });
        var bytes = JsonSerializer.SerializeToUtf8Bytes(new { v = 2, request_id = "synthetic", ok = true, error = (string)null,
            messages = Array.Empty<object>(), capabilities = new[] { "match_profiles_v1" },
            match_profiles = new[] { new { profile_id = "synthetic-pair-" + mode, game_type = mode, attacking_faction = 0,
                defending_faction = 2, maximum_players = 64, team_capacity = 32 } } });
        Check(GameplayBridgeResponseCodec.TryParse(bytes, "synthetic", true, out var hello), "Synthetic waiting profile refused");
        typeof(LocalDmeHost).GetMethod("InitializeFactionMatchmaking", HostInternals)!.Invoke(host, new object[] { hello });
        typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(host, new Server.Dme.Models.World(manager, 20231, 64));
        typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(host, true);
        typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(host, true);
        return host;
    }
}
