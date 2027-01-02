using System.Text.Json.Nodes;
using DotNetty.Common.Internal.Logging;
using RT.Models.MAG;
using Server.Medius;

/// <summary>Subscription options a configured world sends, and a worker's shutdown drain,
/// with invented loopback workers.</summary>
internal static class WorkerDrainChecks
{
    public static void Run()
    {
        int previous = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try
        {
            LeadershipProgressionChecks.RegistrySubscriptionOptions();
            LeadershipProgressionChecks.RegistryWorkerDrainNotice();
        }
        finally { Server.Medius.Program.Settings.MagApplicationId = previous; }
    }

    // A legacy world (no worker ID) and its worker's replacement.
    public static void ReplacedWorker() => LeadershipProgressionChecks.LegacyDrainEndsWithItsWorker();
    public static void ReplacedTwice() => LeadershipProgressionChecks.LegacyDrainThenTwoRestarts();
    public static void OtherCapabilities() => LeadershipProgressionChecks.LegacyWorkerCapabilitiesAreReadAgain();
    public static void WaitingPlayers() => LeadershipProgressionChecks.LegacyDrainKeepsTheQueue();
    public static void RefusedBeforeNotice() => LeadershipProgressionChecks.LegacyDrainRefusalKeepsTheQueue();
    public static void DuringAdmission()
    {
        LeadershipProgressionChecks.LegacyReplacementDuringAdmissionKeepsTheQueue(4000, drain: true);
        LeadershipProgressionChecks.LegacyReplacementDuringAdmissionKeepsTheQueue(4000, drain: false);
        LeadershipProgressionChecks.LegacyReplacementDuringAdmissionKeepsTheQueue(2000, drain: false);
    }
    public static void DuringRetry() => LeadershipProgressionChecks.LegacyDrainDuringARetryKeepsTheQueue();
    public static void SameWorkerDuringAdmission() => LeadershipProgressionChecks.LegacyStreamLossDuringAdmissionKeepsTheMatchOpen();
    public static void SilentReplacement() => LeadershipProgressionChecks.LegacySilentReplacementKeepsTheQueue();
    public static void SilentReplacementInAGap() => LeadershipProgressionChecks.LegacyUnconfiguredWorkerEndsAResume();
    public static void SilentReplacementInAReconnect() => LeadershipProgressionChecks.LegacyUnconfiguredWorkerDuringAReconnect();
    public static void ForgottenFormation() => LeadershipProgressionChecks.LegacyForgottenFormationKeepsTheQueue();

    // A configured registry world.
    public static void RegistryReplacedWorker()
    {
        int previous = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try
        {
            LeadershipProgressionChecks.RegistryDrainEndsWithItsWorker();
            LeadershipProgressionChecks.RegistryDrainRefusalKeepsTheQueue();
            LeadershipProgressionChecks.RegistryForgottenFormationKeepsTheQueue();
        }
        finally { Server.Medius.Program.Settings.MagApplicationId = previous; }
    }

    public static void Codec()
    {
        static bool Parse(JsonObject frame, out GameplayBridgeResponse reply) =>
            GameplayBridgeResponseCodec.TryParse(System.Text.Encoding.UTF8.GetBytes(frame.ToJsonString()), "synthetic", true, out reply);
        JsonObject Frame() => new() { ["v"] = 2, ["request_id"] = "synthetic", ["ok"] = true, ["error"] = null, ["messages"] = new JsonArray() };

        if (!Parse(Frame(), out var plain) || plain.WorkerDraining)
            throw new Exception("A frame without worker_draining was read as draining");
        var draining = Frame(); draining["worker_draining"] = true;
        if (!Parse(draining, out var reply) || !reply.WorkerDraining)
            throw new Exception("A worker_draining frame was not read");
        var falseFlag = Frame(); falseFlag["worker_draining"] = false;
        var refused = Frame(); refused["ok"] = false; refused["error"] = "synthetic_error"; refused["worker_draining"] = true;
        if (Parse(falseFlag, out _) || Parse(refused, out _))
            throw new Exception("worker_draining was accepted as false or on a refusal");

        var refusal = new GameplayWorldSubscriptionRefusedException("subscription_world_mismatch");
        if (refusal.Message.Length == 0 || refusal.Reason != "subscription_world_mismatch" ||
            new GameplayWorldSubscriptionRefusedException("not a code\nline").Reason != "unspecified")
            throw new Exception("A subscription refusal lost its reason or kept unvalidated worker text");
        if (!GameplayWorldSubscription.IsValidControlPlane(Guid.NewGuid().ToString("N")) ||
            GameplayWorldSubscription.IsValidControlPlane("short") || GameplayWorldSubscription.IsValidControlPlane(new string('a', 65)))
            throw new Exception("Control plane names were not bounded like the worker's");
    }
}

internal static partial class LeadershipProgressionChecks
{
    static IReadOnlyList<JsonObject> Subscriptions(RegistryWorker worker) =>
        worker.Requests.Where(r => r["op"]!.GetValue<string>() == "subscribe_world").ToArray();

    /// <summary>World IDs follow configuration order; a world names its Horizon process only to a
    /// worker that can rebind, keeps that name across its own reconnects, and asks for drain
    /// notices only from a worker that sends them.</summary>
    public static void RegistrySubscriptionOptions() => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "options");
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            await using var named = new RegistryWorker("named") { Fence = true, SupportsControlPlane = true };
            await using var draining = new RegistryWorker("draining") { Fence = true, SupportsDrain = true };
            string first;
            await using (var registry = AdoptionRegistry(store, null, AdoptionWorkerRow("named", named.Port), AdoptionWorkerRow("draining", draining.Port)))
            {
                await registry.InitializeAsync();
                Check(World(registry, "draining").WorldId == World(registry, "named").WorldId + 1,
                    "Configured worlds did not take their IDs in configuration order");
                var subscription = Subscriptions(named).Single();
                first = subscription["control_plane"]?.GetValue<string>();
                Check(GameplayWorldSubscription.IsValidControlPlane(first) && subscription["drain_notices"] == null,
                    "A worker with control_plane_rebind_v1 was not told which Horizon process subscribed");
                var plain = Subscriptions(draining).Single();
                Check(plain["control_plane"] == null && plain["drain_notices"]?.GetValue<bool>() == true,
                    "Subscription options were sent to a worker that did not advertise them");

                // The same process reconnecting keeps its name, so the worker keeps its players.
                named.BreakStreams();
                await TickUntil(registry, () => Subscriptions(named).Count >= 2 && World(registry, "named").Ready,
                    "A broken world stream did not resubscribe");
                Check(Subscriptions(named).All(r => r["control_plane"]?.GetValue<string>() == first),
                    "A reconnect from the same Horizon process changed its control plane name");
            }
            await using (var restarted = AdoptionRegistry(store, null, AdoptionWorkerRow("named", named.Port), AdoptionWorkerRow("draining", draining.Port)))
            {
                await restarted.InitializeAsync();
                string second = Subscriptions(named).Last()["control_plane"]?.GetValue<string>();
                Check(GameplayWorldSubscription.IsValidControlPlane(second) && second != first,
                    "A new Horizon process reused the previous process's control plane name");
            }
        }
    });

    /// <summary>A worker that announces its shutdown drain is closed to placement at once,
    /// while another worker keeps admitting.</summary>
    public static void RegistryWorkerDrainNotice() => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "drain", ("alpha", 0), ("bravo", 1));
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            await using var leaving = new RegistryWorker("leaving") { Fence = true, SupportsDrain = true };
            await using var staying = new RegistryWorker("staying") { Fence = true, SupportsDrain = true };
            await using var registry = AdoptionRegistry(store, null, AdoptionWorkerRow("leaving", leaving.Port), AdoptionWorkerRow("staying", staying.Port));
            await registry.InitializeAsync();
            Check(registry.Worlds.All(w => w.Ready && !w.Draining), "Synthetic workers did not open");

            var notice = CohortReply();
            notice["worker_draining"] = true;
            await leaving.PublishAsync(notice);
            await TickUntil(registry, () => World(registry, "leaving").Draining, "A draining worker's notice did not close its world");
            Check(!World(registry, "staying").Draining, "One worker's drain closed another world");

            var queued = new[] { QueueRegistryJoin(registry, store, "alpha", 1), QueueRegistryJoin(registry, store, "bravo", 2) };
            await TickUntil(registry, () => queued.All(t => t.IsCompleted), "Players did not reach the remaining world");
            var replies = await Task.WhenAll(queued);
            Check(replies.All(r => r.Result == 0 && r.WorldId == World(registry, "staying").WorldId) && leaving.Reservations.IsEmpty,
                "A draining worker was offered new players");
        }
    });

    static readonly string[] DrainCapabilities = { "world_stream_resume_v1", "event_replay_v1", "control_plane_rebind_v1", "worker_drain_v1" };

    /// <summary>A legacy world whose stream is open, without the DME listeners StartAsync would open.</summary>
    static async Task OpenLegacyWorld(LocalDmeHost host, ResumableGameplay gameplay)
    {
        var hello = await gameplay.Client.RequestHelloAsync(new { v = 2, request_id = "synthetic-hello", op = "hello" });
        typeof(LocalDmeHost).GetMethod("InitializeGameplayHello", HostInternals)!.Invoke(host, new object[] { hello });
        var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
        typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(host,
            new Server.Dme.Models.World(manager, 20231, Server.Medius.Program.Settings.MagMaximumPlayers));
        typeof(LocalDmeHost).GetField("_sharedDme", HostInternals)!.SetValue(host, true);
        typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(host, true);
        await (Task)typeof(LocalDmeHost).GetMethod("StartWorldStreamAsync", HostInternals)!.Invoke(host, null)!;
        Check(host.IsReady, "World stream did not open admission");
    }

    static async Task<bool> Opens(LocalDmeHost host)
    {
        try { await WaitUntil(() => host.IsReady); return true; }
        catch (TimeoutException) { return false; }
    }

    static void WithLegacyWorld(string[] capabilities, Func<LocalDmeHost, ResumableGameplay, Func<Task<MagJoinGameResponse>>, Task> test,
        bool retail212 = false, TimeProvider clock = null) => WithDirectory(directory =>
    {
        var store = retail212 ? WorkerCapabilityStore(directory) : AdoptionStore(directory, "legacy", ("alpha", 0));
        var settings = Server.Medius.Program.Settings;
        int previous = settings.MagApplicationId;
        uint previousProtocol = settings.MagProtocolVersion;
        settings.MagApplicationId = 20231;
        if (retail212) settings.MagProtocolVersion = 1793;
        try { Run().GetAwaiter().GetResult(); }
        finally { settings.MagApplicationId = previous; settings.MagProtocolVersion = previousProtocol; }

        async Task Run()
        {
            await using var gameplay = new ResumableGameplay { Capabilities = capabilities };
            await using var host = clock == null ? new LocalDmeHost(gameplay.Client, store) :
                new LocalDmeHost(gameplay.Client, store, new LocalDmeHostOptions(20231, 0, 1, 8, null, null,
                    System.Net.IPAddress.Loopback, 10073) { GameplayProtocol = settings.MagProtocolVersion }, clock);
            await OpenLegacyWorld(host, gameplay);
            var session = MakeSession(store, 20231, "alpha", store.ReadForAccount("alpha").Single().Id);
            await test(host, gameplay, () => BeginJoin(host, session).WaitAsync(AdmissionTimeout));
        }
    });

    /// <summary>A drain closes the world for as long as the draining process answers, also after
    /// a reconnect to it. The next process opens the world without a lobby restart.</summary>
    public static void LegacyDrainEndsWithItsWorker() => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        var log = new UdpSourceChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try { await DrainReconnectAndReplace(host, gameplay, join, () => log.Lines("Gameplay worker replaced after its drain").Count); }
        finally { log.Enabled = false; }
    });

    static async Task DrainReconnectAndReplace(LocalDmeHost host, ResumableGameplay gameplay, Func<Task<MagJoinGameResponse>> join, Func<int> reopened)
    {
        // The drain starts while the stream is broken: the missed frames, replayed after the
        // acknowledgement, are older than the drain and do not carry its mark.
        await WaitUntil(() => Position(host) >= 2);
        gameplay.DropStream(lostFrames: 2);
        gameplay.Draining = true;
        await WaitUntil(() => gameplay.Replayed >= 2 && host.GetPlacement() is { Ready: true, Draining: true });
        ulong replayed = Position(host);
        await WaitUntil(() => Position(host) > replayed + 2);
        // The next marked frame would close the world again, so its log line shows a short opening too.
        Check(reopened() == 0, "A frame from before the drain reopened the draining worker's world");
        var refused = await join();
        Check(!host.IsReady && refused.Result == 2 && refused.Result212 == MagJoinResult212.QueueDisabled, "A draining worker's world admitted a player");

        // Another reconnect reaches the same process.
        int subscriptions = gameplay.Requests("subscribe_world").Count;
        gameplay.DropStream(lostFrames: 0);
        await WaitUntil(() => gameplay.Requests("subscribe_world").Count > subscriptions && Position(host) > replayed + 4 &&
            host.GetPlacement() is { Ready: true, Draining: true });
        Check(!host.IsReady && (await join()).Result == 2 && gameplay.Count("reserve") == 0,
            "A reconnect to the same draining worker reopened its world");

        Check(reopened() == 0, "The draining worker's world was reported open");
        gameplay.Restart();
        Check(await Opens(host) && gameplay.Refusals == 1 && reopened() == 1 && !host.GetPlacement().Draining, "The replaced worker's world stayed closed");
        Check((await join()).Result == 0, "The replaced worker's world refused a join");

        // The next drain closes it again.
        gameplay.Draining = true;
        await WaitUntil(() => !host.IsReady);
        Check(host.GetPlacement().Draining, "A second drain did not close the world");
    }

    /// <summary>The worker drains and exits; its replacement refuses the resume, stops, and starts once more.</summary>
    public static void LegacyDrainThenTwoRestarts() => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
        gameplay.Offline = true;
        gameplay.StopAfterNextRefusal();
        gameplay.Restart();
        await Task.Delay(1500);
        Check(!host.IsReady && (await join()).Result == 2, "A world without a worker admitted a player");
        gameplay.Offline = false;
        await WaitUntil(() => gameplay.Refusals == 1 && gameplay.Offline);
        gameplay.Restart();
        gameplay.Offline = false;
        Check(await Opens(host) && (await join()).Result == 0, "The world stayed closed after its worker was replaced twice");
    });

    /// <summary>What a worker can do is read again once its stream is lost: an older worker is not asked for
    /// options it refuses, and the options come back with a worker that has them.</summary>
    public static void LegacyWorkerCapabilitiesAreReadAgain() => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
        gameplay.Capabilities = Array.Empty<string>();
        gameplay.Restart();
        Check(await Opens(host) && (await join()).Result == 0, "A replacement without worker_drain_v1 left the world closed");
        var plain = gameplay.Requests("subscribe_world").Last();
        Check(!plain.ContainsKey("drain_notices") && !plain.ContainsKey("positions") && !plain.ContainsKey("control_plane"),
            "An older worker was asked for options it does not list");

        gameplay.Capabilities = DrainCapabilities;
        gameplay.Restart();
        await WaitUntil(() => gameplay.Requests("subscribe_world").Last().ContainsKey("drain_notices") && host.IsReady);
        Check(gameplay.Requests("subscribe_world").Last()["positions"]?.GetValue<bool>() == true,
            "Frame positions were not asked for again from a worker that has them");
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
    });

    static void WithLegacyQueue(int minimumPlayers, Func<LocalDmeHost, ResumableGameplay, Func<string, (Task<MagJoinGameResponse> Reply, Func<int> Notices)>, Task> test,
        GameplayAdmissionPolicy admission = null) => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "queue", ("valor", 0), ("sver", 2), ("late", 0));
        WithMainWorldSettings(1793, null, () =>
        {
            Server.Medius.Program.Settings.MagMinimumPlayers = minimumPlayers;
            Run().GetAwaiter().GetResult();
        });

        async Task Run()
        {
            await using var gameplay = new ResumableGameplay {
                Capabilities = DrainCapabilities.Concat(new[] { "match_profiles_v1", "bot_fill_v1" }).ToArray(), Profiles = SabotageProfiles };
            await using var host = new LocalDmeHost(gameplay.Client, store) { AdmissionPolicy = admission ?? GameplayAdmissionPolicy.Default };
            await OpenLegacyWorld(host, gameplay);
            Check(host.UsesFactionMatchmaking, "Synthetic worker did not enable faction matchmaking");
            using var stop = new CancellationTokenSource();
            var ticks = Task.Run(async () => { while (!stop.IsCancellationRequested) { await host.TickWorldAsync(); await Task.Delay(20); } });
            int transaction = 0;
            try
            {
                await test(host, gameplay, account =>
                {
                    var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                    int notices = 0;
                    host.QueueJoin(MakeSession(store, 20231, account, store.ReadForAccount(account).Single().Id),
                        new MagRetailJoinGameRequest { TransactionId = ++transaction, Preference = 1, Value = 0 },
                        message => { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); else Interlocked.Increment(ref notices); }, () => true);
                    return (reply.Task, () => Volatile.Read(ref notices));
                });
            }
            finally { stop.Cancel(); await ticks; }
        }
    });

    /// <summary>A player already waiting keeps their place through the drain and is placed on the next
    /// worker; a player who asks during the drain is told the queue is disabled.</summary>
    public static void LegacyDrainKeepsTheQueue() => WithLegacyQueue(2, async (host, gameplay, queue) =>
    {
        var waiting = queue("valor");
        await WaitUntil(() => waiting.Notices() > 0);
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
        var refused = await queue("late").Reply.WaitAsync(AdmissionTimeout);
        Check(refused.Result == 2 && refused.Result212 == MagJoinResult212.QueueDisabled, "A join during a drain was not refused as disabled");
        gameplay.Restart();
        Check(await Opens(host), "The replaced worker's world stayed closed to the queue");
        Check(!waiting.Reply.IsCompleted, "A waiting player was answered by the drain");
        var second = queue("sver");
        var replies = await Task.WhenAll(waiting.Reply, second.Reply).WaitAsync(AdoptionDeadline);
        Check(replies.All(reply => reply.Result == 0) && waiting.Reply.Result.WorldId == second.Reply.Result.WorldId,
            "The waiting player was not placed on the replaced worker");
    });

    /// <summary>The worker starts to drain between a formation and its reserve, before its notice arrives. The
    /// player keeps their place, and the next worker is told the formation before it is asked to reserve.</summary>
    public static void LegacyDrainRefusalKeepsTheQueue() => WithLegacyQueue(1, async (host, gameplay, queue) =>
    {
        gameplay.RefuseReservesAsDraining = true;
        var waiting = queue("valor");
        await WaitUntil(() => gameplay.Count("reserve") >= 1);
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
        await Task.Delay(300);
        Check(!waiting.Reply.IsCompleted, "A player the draining worker refused lost their place in the queue");
        int selections = gameplay.Count("select_match_profile");
        gameplay.Restart();
        var reply = await waiting.Reply.WaitAsync(AdoptionDeadline);
        Check(reply.Result == 0 && gameplay.Count("select_match_profile") == selections + 1,
            "The replaced worker was not given the formation before its first reserve");
        Check(gameplay.Count("release") == 0, "A reserve the worker refused before storing it was released there");
    });

    /// <summary>The worker is replaced while it still owes the answer to the first of two reserves. Neither
    /// player may be sent to the next worker with the old formation, or lose their place.</summary>
    public static void LegacyReplacementDuringAdmissionKeepsTheQueue(int deadlineMilliseconds, bool drain) => WithLegacyQueue(2, async (host, gameplay, queue) =>
    {
        string label = $"deadline={deadlineMilliseconds} drain={drain}";
        gameplay.UnansweredReserves = 1;
        var players = new[] { queue("valor"), queue("sver") };
        await WaitUntil(() => gameplay.Count("reserve") == 1);
        if (drain)
        {
            gameplay.Draining = true;
            await WaitUntil(() => host.GetPlacement().Draining);
        }
        int selections = gameplay.Count("select_match_profile");
        gameplay.Restart();
        await AllAdmitted(label, players);
        Check(gameplay.Count("select_match_profile") == selections + 1, $"{label}: the next worker was not given a new formation");
        // The unanswered reserve, at most one retry of it under the old formation, and one for each player at last.
        Check(gameplay.Count("reserve") <= 4, $"{label}: the second player was sent to the next worker with the old formation");
    }, new GameplayAdmissionPolicy(GameplayAdmissionPolicy.DefaultAttempts, TimeSpan.FromMilliseconds(deadlineMilliseconds)));

    static async Task AllAdmitted(string label, params (Task<MagJoinGameResponse> Reply, Func<int> Notices)[] players)
    {
        try { await Task.WhenAll(players.Select(player => player.Reply)).WaitAsync(TimeSpan.FromSeconds(20)); }
        catch (TimeoutException) { }
        Check(players.All(player => player.Reply.IsCompleted && player.Reply.Result.Result == 0), $"{label}: a queued player was not admitted: " +
            string.Join(", ", players.Select(player => player.Reply.IsCompleted ? $"{player.Reply.Result.Result}/{player.Reply.Result.Result212}" : "still waiting")));
    }

    /// <summary>The first of two reserves goes unanswered while the stream is lost and reopens on the same worker
    /// process. Its retry must not enter that worker's old formation alone: the others would never follow.</summary>
    public static void LegacyStreamLossDuringAdmissionKeepsTheMatchOpen() => WithLegacyQueue(2, async (host, gameplay, queue) =>
    {
        gameplay.UnansweredReserves = 1;
        var players = new[] { queue("valor"), queue("sver") };
        await WaitUntil(() => gameplay.Count("reserve") == 1);
        gameplay.DropStreamAndFrames();
        await WaitUntil(() => gameplay.Refusals == 1);
        await AllAdmitted("same worker", players);
        await AllAdmitted("same worker, late", queue("late"));
    }, new GameplayAdmissionPolicy(GameplayAdmissionPolicy.DefaultAttempts, TimeSpan.FromSeconds(4)));

    /// <summary>The worker vanishes without closing its stream, and its replacement answers the retry before the
    /// lobby misses a frame. It was never configured, which tells the lobby that the stream it holds is dead.</summary>
    public static void LegacySilentReplacementKeepsTheQueue() => WithLegacyQueue(2, async (host, gameplay, queue) =>
    {
        int subscriptions = gameplay.Count("subscribe_world");
        gameplay.UnansweredReserves = 1;
        var players = new[] { queue("valor"), queue("sver") };
        await WaitUntil(() => gameplay.Count("reserve") == 1);
        gameplay.RestartSilently();
        await AllAdmitted("silent replacement", players);
        Check(gameplay.Count("subscribe_world") > subscriptions, "Players were admitted while the lobby still held the dead worker's stream");
    }, new GameplayAdmissionPolicy(GameplayAdmissionPolicy.DefaultAttempts, TimeSpan.FromSeconds(1)));

    /// <summary>The same news while the lobby waits to resume a broken stream. The next worker does not know the
    /// players of the match, so they are released instead of kept as if the stream had resumed.</summary>
    public static void LegacyUnconfiguredWorkerEndsAResume() => WithLegacyQueue(1, async (host, gameplay, queue) =>
    {
        await AllAdmitted("before the gap", queue("valor"));
        gameplay.Restart();
        await WaitUntil(() => (bool)typeof(LocalDmeHost).GetField("_worldStreamResuming", HostInternals)!.GetValue(host)!);
        typeof(LocalDmeHost).GetMethod("GameplayConfigurationLost", HostInternals)!.Invoke(host, null);
        await WaitUntil(() => host.IsReady);
        Check(host.GetAccountOwnership("valor") == LocalDmeAccountOwnership.None, "A player of the lost worker was kept on one that does not know them");
        await AllAdmitted("after the gap", queue("late"));
    });

    /// <summary>The news arrives after the lobby decided to resume, while it configures the worker for that.
    /// The position is gone, so the next stream is a new one and not a resume.</summary>
    public static void LegacyUnconfiguredWorkerDuringAReconnect() => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        Check((await join()).Result == 0, "Synthetic admission failed");
        int configurations = gameplay.Count("configure_match");
        var configured = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        gameplay.ConfigurationAnswered = configured.Task;
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("configure_match") > configurations);
        typeof(LocalDmeHost).GetMethod("GameplayConfigurationLost", HostInternals)!.Invoke(host, null);
        configured.SetResult();
        await WaitUntil(() => host.IsReady);
        Check(LiveReservations(host) == 0, "A player of the lost worker was kept on a stream that did not resume");
        Check((await join()).Result == 0, "The player could not join the next worker");
    });

    /// <summary>The worker records a reserve but its answer comes too late. The release empties the worker, which
    /// then forgets the formation and refuses the retry. The player waits for a new formation; the healthy
    /// stream stays.</summary>
    public static void LegacyForgottenFormationKeepsTheQueue() => WithLegacyQueue(2, async (host, gameplay, queue) =>
    {
        int subscriptions = gameplay.Count("subscribe_world"), selections = gameplay.Count("select_match_profile");
        gameplay.LateReserves = 1;
        await AllAdmitted("forgotten formation", queue("valor"), queue("sver"));
        Check(gameplay.Count("select_match_profile") == selections + 2, "The worker was not given a new formation");
        Check(gameplay.Count("subscribe_world") == subscriptions, "A healthy worker's stream was closed");
    }, new GameplayAdmissionPolicy(GameplayAdmissionPolicy.DefaultAttempts, TimeSpan.FromSeconds(1)));

    /// <summary>The same refusal in a configured registry returns the players to the shared queue.</summary>
    public static void RegistryForgottenFormationKeepsTheQueue() => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "formation-forgotten", ("alpha", 0), ("bravo", 1));
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            await using var worker = new RegistryWorker("first") { Fence = true, RefuseReservesWith = "match_profile_not_selected" };
            await using var registry = AdoptionRegistry(store, null, AdoptionWorkerRow("first", worker.Port));
            await registry.InitializeAsync();
            var queued = new[] { QueueRegistryJoin(registry, store, "alpha", 1), QueueRegistryJoin(registry, store, "bravo", 2) };
            await TickUntil(registry, () => worker.Requests.Any(r => r["op"]!.GetValue<string>() == "reserve"), "No reserve reached the worker");
            await TickFor(registry, TimeSpan.FromMilliseconds(300));
            Check(queued.All(t => !t.IsCompleted), "A registry player lost their place when the worker had forgotten the formation");
            // The worker refused before it stored anything, so there is nothing to release and no reward can follow.
            var host = ((System.Collections.IEnumerable)typeof(MagWorldRegistry).GetField("_slots", HostInternals)!.GetValue(registry)!)
                .Cast<object>().Select(slot => (LocalDmeHost)slot.GetType().GetField("Host")!.GetValue(slot)!).Single();
            var owners = (System.Collections.IDictionary)typeof(LocalDmeHost).GetField("_rewardOwners", HostInternals)!.GetValue(host)!;
            await TickUntil(registry, () => worker.Requests.Count(r => r["op"]!.GetValue<string>() == "reserve") > 2 && owners.Count == 0,
                "Refused reserves left reward owners behind");
            Check(worker.Requests.All(r => r["op"]!.GetValue<string>() != "release"), "A refused reserve was released on the worker");
            worker.RefuseReservesWith = null;
            await TickUntil(registry, () => queued.All(t => t.IsCompleted), "The players were not placed again");
            Check(queued.All(t => t.Result.Result == 0), "A placed registry player was refused");
        }
    });

    /// <summary>A first reserve goes unanswered and the drain is announced before the join tries again.</summary>
    public static void LegacyDrainDuringARetryKeepsTheQueue() => WithLegacyQueue(1, async (host, gameplay, queue) =>
    {
        var released = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        gameplay.UnansweredReserves = 1;
        gameplay.ReleasesAnswered = released.Task;
        var waiting = queue("valor");
        await WaitUntil(() => gameplay.Count("release") == 1);
        gameplay.Draining = true;
        await WaitUntil(() => host.GetPlacement().Draining);
        released.SetResult();
        await Task.Delay(500);
        Check(!waiting.Reply.IsCompleted && gameplay.Count("reserve") == 1, "A join retried during a drain lost its place in the queue");
        gameplay.Restart();
        Check((await waiting.Reply.WaitAsync(AdoptionDeadline)).Result == 0, "The retried join was not placed on the next worker");
    }, new GameplayAdmissionPolicy(3, TimeSpan.FromSeconds(1)));

    /// <summary>A solo player the draining registry worker refuses returns to the global queue.</summary>
    public static void RegistryDrainRefusalKeepsTheQueue() => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "drain-refused", ("alpha", 0), ("bravo", 1));
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            await using var worker = new RegistryWorker("first") { Fence = true, SupportsDrain = true, RefuseReservesWith = "worker_draining" };
            await using var registry = AdoptionRegistry(store, null, AdoptionWorkerRow("first", worker.Port));
            await registry.InitializeAsync();
            var queued = new[] { QueueRegistryJoin(registry, store, "alpha", 1), QueueRegistryJoin(registry, store, "bravo", 2) };
            await TickUntil(registry, () => worker.Requests.Any(r => r["op"]!.GetValue<string>() == "reserve"), "No reserve reached the draining worker");
            worker.Draining = true;
            await TickUntil(registry, () => World(registry, "first").Draining, "A draining worker's notice did not close its world");
            await TickFor(registry, TimeSpan.FromMilliseconds(300));
            Check(queued.All(t => !t.IsCompleted), "A solo player the draining worker refused lost their place");
            Check(worker.Requests.All(r => r["op"]!.GetValue<string>() != "release"), "A refused reserve was released on the worker");
            worker.Draining = false;
            worker.RefuseReservesWith = null;
            await RestartWorker(registry, worker, "first", "fixture-second");
            await TickUntil(registry, () => queued.All(t => t.IsCompleted), "The refused players were not placed on the next worker");
            Check(queued.All(t => t.Result.Result == 0), "The next worker's world refused a waiting player");
        }
    });

    /// <summary>A registry world gets a new host for a new incarnation, so a drain ends with its worker. The
    /// operator's drain belongs to the entry and stays.</summary>
    public static void RegistryDrainEndsWithItsWorker() => WithDirectory(directory =>
    {
        var store = AdoptionStore(directory, "drain-replaced", ("alpha", 0), ("bravo", 1));
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            await using var worker = new RegistryWorker("first") { Fence = true, SupportsDrain = true };
            JsonObject Configuration(bool draining)
            {
                var row = AdoptionWorkerRow("first", worker.Port);
                row["draining"] = draining;
                return new JsonObject { ["format"] = "mag_world_registry_v1", ["application_id"] = 20231, ["client_address"] = "192.0.2.9",
                    ["client_tcp_port"] = 12073, ["workers"] = new JsonArray(row) };
            }
            static MagWorldRegistryConfig Parse(JsonObject configuration) => MagWorldRegistryConfig.Parse(configuration.ToJsonString());
            await using var registry = new MagWorldRegistry(Parse(Configuration(false)), store);
            await registry.InitializeAsync();

            async Task Drain()
            {
                worker.Draining = true;
                await TickUntil(registry, () => World(registry, "first").Draining, "A draining worker's notice did not close its world");
                int subscriptions = Subscriptions(worker).Count;
                worker.BreakStreams();
                await TickUntil(registry, () => Subscriptions(worker).Count > subscriptions && World(registry, "first").Ready,
                    "A draining worker's stream did not resubscribe");
                Check(World(registry, "first").Draining, "A reconnect to the same draining worker reopened its world");
            }
            async Task Replace(string incarnation)
            {
                worker.Draining = false;
                await RestartWorker(registry, worker, "first", incarnation);
                await TickUntil(registry, () => World(registry, "first") is { Ready: true } world && world.IncarnationId == incarnation,
                    "The replaced worker was not adopted");
            }

            await Drain();
            await Replace("fixture-second");
            Check(!World(registry, "first").Draining, "An adopted worker inherited the drain of the one before it");

            await Drain();
            registry.ApplyDrainPolicy(Parse(Configuration(true)));
            await Replace("fixture-third");
            var queued = new[] { QueueRegistryJoin(registry, store, "alpha", 1), QueueRegistryJoin(registry, store, "bravo", 2) };
            await TickFor(registry, TimeSpan.FromSeconds(1.5));
            Check(World(registry, "first").Draining && queued.All(t => !t.IsCompleted) && worker.Reservations.IsEmpty,
                "A replaced worker lifted the operator's drain");
            registry.ApplyDrainPolicy(Parse(Configuration(false)));
            await TickUntil(registry, () => queued.All(t => t.IsCompleted), "Players were not placed after the operator's drain ended");
            Check(queued.All(t => t.Result.Result == 0), "The replaced worker's world refused a join");
        }
    });
}
