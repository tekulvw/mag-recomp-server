using DotNetty.Common.Internal.Logging;
using Server.Medius;

// Check the character sent to the loopback worker, including the distinction
// between an enabled award and a field an older worker cannot parse.
internal static partial class LeadershipProgressionChecks
{
    static LocalCharacterStore WorkerCapabilityStore(string directory)
    {
        var catalog = LegacyCatalog();
        catalog["table"]!["Awards"]!["EnemyKillAssist"] = 2.5;
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new PlainFileCommitter())
            { ProgressionCatalog = Load(directory, catalog) };
        Create(store, "alpha", "Alpha");
        return store;
    }

    static bool AssistEnabled(ResumableGameplay gameplay) =>
        gameplay.Requests("reserve").Last()["character"]!["assist_rewards_enabled"]?.GetValue<bool>() == true;

    public static void MissedWorkerHello() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        gameplay.Capabilities = new[] { "assist_rewards_v1" };
        gameplay.UnansweredHellos = 1; // The next configure, subscribe and reserve will all succeed.
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("subscribe_world") > 1 && host.IsReady);
        Check((await join()).Result == 0 && AssistEnabled(gameplay),
            "The first reserve after a missed hello omitted the replacement's assist field");
    }, retail212: true);

    public static void WorkerUpgradeAndRollback() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        var log = new UdpSourceChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            Check(gameplay.Count("hello") == 1, "Startup repeated discovery");
            gameplay.Capabilities = new[] { "world_stream_resume_v1", "assist_rewards_v1" };
            gameplay.Restart();
            await WaitUntil(() => gameplay.Count("subscribe_world") > 1 && host.IsReady);
            Check((await join()).Result == 0 && AssistEnabled(gameplay), "Upgrade missed the new field");
            int reads = gameplay.Count("hello");
            gameplay.DropStream(lostFrames: 1);
            await WaitUntil(() => gameplay.Requests("subscribe_world").Last()["resume"] != null && host.IsReady);
            Check(gameplay.Count("hello") == reads && LiveReservations(host) == 1, "Resume repeated discovery or lost a player");

            // The replacement still numbers frames, but cannot resume the old process's stream.
            gameplay.Capabilities = new[] { "world_stream_resume_v1" };
            gameplay.Restart();
            await WaitUntil(() => gameplay.Refusals > 0 && host.IsReady);
            Check((await join()).Result == 0 &&
                !gameplay.Requests("reserve").Last()["character"]!.AsObject().ContainsKey("assist_rewards_enabled"),
                "Rollback received an unknown assist field");
            var changes = log.Lines("Gameplay worker capabilities changed:");
            Check(changes.Count == 2 && changes[0].Contains("added=[assist_rewards_v1,world_stream_resume_v1] removed=[]") &&
                changes[1].Contains("added=[] removed=[assist_rewards_v1]"), "Expected one capability delta per replacement");
        }
        finally { log.Enabled = false; }
    }, retail212: true);

    public static void WorkerChangedDuringDiscovery() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        int configurations = gameplay.Count("configure_match");
        var configure = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        gameplay.ConfigurationAnswered = configure.Task;
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("configure_match") > configurations);
        // A second process takes over after hello and accepts exactly the same stream options.
        gameplay.Capabilities = new[] { "assist_rewards_v1" };
        gameplay.Restart();
        configure.SetResult();
        await WaitUntil(() => gameplay.Count("subscribe_world") > 1 && host.IsReady);
        Check((await join()).Result == 0 && AssistEnabled(gameplay), "Admission used a hello from before the swap");
    }, retail212: true);

    public static void WorkerDiscoveryOutage() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        var log = new UdpSourceChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            gameplay.UnansweredHellos = 2;
            gameplay.Restart();
            await WaitUntil(() => gameplay.Count("hello") >= 3 || gameplay.Count("subscribe_world") > 1);
            Check(gameplay.Count("subscribe_world") == 1 && !host.IsReady && (await join()).Result != 0 &&
                gameplay.Count("reserve") == 0, "Discovery failure allowed a subscription or admission");
            Check(await Opens(host), "The world did not reopen after discovery recovered");
            Check(log.Lines("Gameplay worker capability read failed:").Count == 1, "Expected one warning for the outage");
            Check(log.Lines("Gameplay worker capability read recovered:").Count == 1 &&
                log.Lines("Gameplay worker capabilities changed:").Count == 0, "Expected one recovery for unchanged capabilities");
        }
        finally { log.Enabled = false; }
    }, retail212: true);

    sealed class DiscoveryClock : TimeProvider
    {
        public volatile int Seconds;
        public override long GetTimestamp() => Seconds * TimestampFrequency;
    }

    public static void WorkerDiscoveryWarnings()
    {
        var clock = new DiscoveryClock();
        WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
        {
            var log = new UdpSourceChecks.CapturedLog();
            InternalLoggerFactory.DefaultFactory.AddProvider(log);
            try
            {
                gameplay.UnansweredHellos = 1;
                var times = new Queue<int>(new[] { 4, 33, 34, 35 });
                gameplay.OnHello = reply =>
                {
                    if (times.TryDequeue(out int seconds))
                    {
                        clock.Seconds = seconds;
                        if (seconds < 35) reply["capabilities"]!.AsArray().RemoveAt(1); // No active_loadout_refresh_v1.
                    }
                    return Task.CompletedTask;
                };
                gameplay.Restart();
                await WaitUntil(() => gameplay.Count("subscribe_world") > 1 && host.IsReady);
                var warnings = log.Lines("Gameplay worker capability read failed:");
                Check(warnings.Count == 3 && warnings[0].Contains("reason=Unavailable") &&
                    warnings[1].Contains("reason=missing_required_capabilities closed_seconds=4") &&
                    warnings[2].Contains("reason=missing_required_capabilities closed_seconds=34"),
                    "Expected the changed reason immediately and again after 30 seconds of the same failure");
                Check(log.Lines("Gameplay worker capability read recovered:").Single().Contains("closed_seconds=35"),
                    "Recovery lost the duration across reasons");
            }
            finally { log.Enabled = false; }
        }, retail212: true, clock: clock);
    }

    public static void WorkerHelloRefused() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        var log = new UdpSourceChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            var errors = new Queue<string>(new[] { "worker_busy", "worker_busy", "worker_draining" });
            gameplay.OnHello = reply =>
            {
                if (errors.TryDequeue(out string code))
                {
                    reply["ok"] = false;
                    reply["error"] = code;
                    reply.Remove("capabilities");
                }
                return Task.CompletedTask;
            };
            gameplay.Restart();
            await WaitUntil(() => gameplay.Count("subscribe_world") > 1 && host.IsReady);
            var warnings = log.Lines("Gameplay worker capability read failed:");
            Check(warnings.Count == 2 && warnings[0].Contains("reason=refused error=worker_busy") &&
                warnings[1].Contains("reason=refused error=worker_draining"), "Missing or repeated worker refusal code");
        }
        finally { log.Enabled = false; }
    }, retail212: true);

    public static void SlowWorkerHello() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        gameplay.OnHello = _ => Task.Delay(GameplayBridge.RequestDeadline + TimeSpan.FromMilliseconds(250));
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("hello") > 3 || (gameplay.Count("subscribe_world") > 1 && host.IsReady));
        Check(gameplay.Count("hello") == 3 && host.IsReady, "Slow reconnect hello timed out or retried");
    }, retail212: true);

    public static void WorkerRefusedOptions() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        gameplay.Capabilities = new[] { "world_stream_resume_v1", "assist_rewards_v1" };
        gameplay.RefusePositions = true;
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("subscribe_world") >= 3 && host.IsReady);
        var requests = gameplay.Requests("subscribe_world");
        Check(requests[1].ContainsKey("positions") && !requests.Last().ContainsKey("positions") &&
            (await join()).Result == 0 && AssistEnabled(gameplay), "Refused options blocked the plain subscription");
    }, retail212: true);

    public static void WorkerConfirmationCancelled() => WithLegacyWorld(Array.Empty<string>(), async (host, gameplay, join) =>
    {
        int configurations = gameplay.Count("configure_match");
        var configure = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        gameplay.ConfigurationAnswered = configure.Task;
        gameplay.Restart();
        await WaitUntil(() => gameplay.Count("configure_match") > configurations);
        gameplay.HelloAnswered = new TaskCompletionSource().Task;
        configure.SetResult();
        await WaitUntil(() => gameplay.Count("hello") == 3);
        Check(!host.IsReady && (await join()).Result != 0 && gameplay.Count("reserve") == 0,
            "Subscription acknowledgement alone opened admission");
        // Shutdown interrupts the pending read before its bridge deadline.
        await host.DisposeAsync().AsTask().WaitAsync(TimeSpan.FromSeconds(1));
    }, retail212: true);
}
