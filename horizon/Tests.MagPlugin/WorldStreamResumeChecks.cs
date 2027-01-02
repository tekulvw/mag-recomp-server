using System.Collections;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Text.Json.Nodes;
using Server.Medius;

// world_stream_resume_v1 and event_replay_v1. A broken world stream to the same
// worker process keeps every player and replays the frames that were in flight;
// a restarted worker or a gap longer than the grace period still releases them.
// An unanswered event is sent again with its original request ID.
internal static partial class LeadershipProgressionChecks
{
    public static void WorldStreamResumeKeepsPlayers() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        Create(store, "alpha", "Alpha");
        var settings = Server.Medius.Program.Settings;
        int previousApp = settings.MagApplicationId;
        settings.MagApplicationId = 20231;
        try { Run().GetAwaiter().GetResult(); }
        finally { settings.MagApplicationId = previousApp; }

        async Task Run()
        {
            await using var gameplay = new ResumableGameplay();
            await using var host = new LocalDmeHost(gameplay.Client, store);
            var hello = await gameplay.Client.RequestHelloAsync(new { v = 2, request_id = "synthetic-hello", op = "hello" });
            typeof(LocalDmeHost).GetMethod("InitializeGameplayHello", HostInternals)!.Invoke(host, new object[] { hello });
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            typeof(LocalDmeHost).GetProperty(nameof(LocalDmeHost.World))!.SetValue(host,
                new Server.Dme.Models.World(manager, 20231, Server.Medius.Program.Settings.MagMaximumPlayers));
            typeof(LocalDmeHost).GetField("_ready", HostInternals)!.SetValue(host, true);
            typeof(LocalDmeHost).GetField("_worldStreamResumeGrace", HostInternals)!.SetValue(host, TimeSpan.FromSeconds(3));
            await (Task)typeof(LocalDmeHost).GetMethod("StartWorldStreamAsync", HostInternals)!.Invoke(host, null)!;
            Check(host.IsReady, "World stream did not open admission");
            var first = gameplay.Requests("subscribe_world").Single();
            Check(first["positions"]?.GetValue<bool>() == true && first["resume"] == null,
                "A resumable worker was not asked for frame positions");

            var session = MakeSession(store, 20231, "alpha", 1);
            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Synthetic admission failed");
            Check(LiveReservations(host) == 1, "Admission did not hold a reservation");

            // 1. The stream breaks while two frames are still in flight. The same
            // process accepts the resume and replays exactly what was missed.
            await WaitUntil(() => Position(host) >= 3);
            int subscriptions = gameplay.Requests("subscribe_world").Count;
            gameplay.DropStream(lostFrames: 2);
            await WaitUntil(() => gameplay.Requests("subscribe_world").Count > subscriptions && host.IsReady);
            var resume = gameplay.Requests("subscribe_world").Last();
            Check(resume["resume"]?["epoch"]?.GetValue<string>() == gameplay.Epoch, "Resume named another worker process");
            ulong after = resume["resume"]!["after"]!.GetValue<ulong>();
            Check(after < gameplay.Sequence, "Resume did not ask for the frames lost in flight");
            await WaitUntil(() => Position(host) > after + 2);
            Check(gameplay.Count("release") == 0, "A resumed stream released its players");
            Check(LiveReservations(host) == 1, "A resumed stream lost its reservation");
            Check(gameplay.Replayed >= 2, "The lost frames were not replayed");

            // 2. Retried events keep their request ID and order.
            var reservation = OnlyReservation(host);
            gameplay.AnswerEventsAfterAttempts(2);
            await SendEvent(host, reservation, "0a");
            await WaitUntil(() => gameplay.EventAttempts().Count == 2);
            var attempts = gameplay.EventAttempts();
            Check(attempts.Select(a => a["request_id"]!.GetValue<string>()).Distinct().Count() == 1,
                "A retried event did not keep its request ID");
            Check(attempts.All(a => a["payload_hex"]!.GetValue<string>() == "0a"), "A retried event changed its payload");
            Check(LiveReservations(host) == 1, "A retried event released the player");
            // Without the worker's replay capability, an event is never repeated.
            typeof(LocalDmeHost).GetField("_supportsEventReplay", HostInternals)!.SetValue(host, false);
            gameplay.AnswerEventsAfterAttempts(2);
            await SendEvent(host, reservation, "0b");
            await WaitUntil(() => gameplay.EventAttempts().Count == 3);
            await Task.Delay(800);
            Check(gameplay.EventAttempts().Count == 3, "An event was repeated without event_replay_v1");

            // 3. A gap that outlasts the grace period releases the players.
            gameplay.RefuseSubscriptions(true);
            gameplay.DropStream(lostFrames: 0);
            await WaitUntil(() => gameplay.Count("release") == 1);
            Check(LiveReservations(host) == 0, "An unrecoverable gap kept its reservation");
            gameplay.RefuseSubscriptions(false);
            await WaitUntil(() => host.IsReady);
            Check(gameplay.Requests("subscribe_world").Last()["resume"] == null, "A released stream still asked to resume");

            // 4. A restarted worker cannot replay the stream: its players are released.
            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Readmission failed");
            await WaitUntil(() => Position(host) >= 2);
            gameplay.Restart();
            await WaitUntil(() => gameplay.Count("release") == 2);
            Check(gameplay.Refusals >= 1, "The restarted worker was never asked to resume");
            Check(LiveReservations(host) == 0, "A restarted worker kept a reservation it cannot replay");
            await WaitUntil(() => host.IsReady);
        }
    });

    /// <summary>A worker whose world step keeps failing accepts every resume and breaks the stream again.
    /// Those reconnects are one interruption: its grace period ends and the players are released. The
    /// world then opens again under the ordinary rules, as after any other lost stream.</summary>
    /// <param name="framesBeforeFailure">Live frames each stream still delivers before the next failure.</param>
    public static void WorldStreamThatKeepsBreakingReleases(int framesBeforeFailure) => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        var grace = TimeSpan.FromSeconds(6);
        typeof(LocalDmeHost).GetField("_worldStreamResumeGrace", HostInternals)!.SetValue(host, grace);
        Check((await join()).Result == 0, "Synthetic admission failed");
        await WaitUntil(() => Position(host) >= 2);
        var reservation = OnlyReservation(host);
        int Resumes() => gameplay.Requests("subscribe_world").Count(r => r["resume"] != null);

        var broken = System.Diagnostics.Stopwatch.StartNew();
        gameplay.FailStepsAfter = framesBeforeFailure;
        while (LiveReservations(host) > 0 && broken.Elapsed < 3 * grace) await Task.Delay(25);
        Check(LiveReservations(host) == 0, $"A stream that broke after each of {Resumes()} resumes kept its players past the grace period");
        Check(broken.Elapsed >= grace, "The players were released before the grace period ended");
        Check(Resumes() >= 1 && gameplay.Refusals == 0, "The stream never resumed before its players were released");
        Check((string)reservation.GetType().GetField("ReleaseReason")!.GetValue(reservation)! == "world_stream_gap",
            "The players were not released as after a lost stream");
        await WaitUntil(() => gameplay.Count("release") == 1);
        Check(host.World.Clients.Count == 0, "A released player kept its game connection");

        gameplay.FailStepsAfter = null;
        Check(await Opens(host) && (await join()).Result == 0, "The world stayed closed after its worker recovered");
        // The next interruption has the whole grace period again.
        int resumes = Resumes();
        gameplay.DropStream(lostFrames: 1);
        await WaitUntil(() => Resumes() > resumes && host.IsReady);
        Check(LiveReservations(host) == 1 && gameplay.Count("release") == 1, "The next short interruption released its players");
    });

    /// <summary>Short interruptions, each followed by a stream that proved healthy, are separate: together
    /// they may outlast the grace period.</summary>
    public static void SeparateWorldStreamBreaksKeepPlayers() => WithLegacyWorld(DrainCapabilities, async (host, gameplay, join) =>
    {
        var grace = TimeSpan.FromSeconds(6);
        var proven = TimeSpan.FromMilliseconds(500);
        typeof(LocalDmeHost).GetField("_worldStreamResumeGrace", HostInternals)!.SetValue(host, grace);
        typeof(LocalDmeHost).GetField("_worldStreamProvenAfter", HostInternals)!.SetValue(host, proven);
        Check((await join()).Result == 0, "Synthetic admission failed");
        await WaitUntil(() => Position(host) >= 2);
        var first = System.Diagnostics.Stopwatch.StartNew();
        for (int breaks = 0; breaks < 4 || first.Elapsed < 1.5 * grace; breaks++)
        {
            int subscriptions = gameplay.Count("subscribe_world");
            gameplay.DropStream(lostFrames: 1);
            await WaitUntil(() => gameplay.Count("subscribe_world") > subscriptions && host.IsReady);
            // The stream is acknowledged, so a frame routed after this wait proves it healthy.
            await Task.Delay(proven);
            ulong position = Position(host);
            await WaitUntil(() => Position(host) > position + 1);
            Check(LiveReservations(host) == 1 && gameplay.Count("release") == 0,
                $"Interruption {breaks + 1}, after a healthy stream, released its players");
        }
    });

    static ulong Position(LocalDmeHost host)
    {
        var position = (GameplayWorldStreamPosition)typeof(LocalDmeHost).GetField("_worldStreamPosition", HostInternals)!.GetValue(host);
        return position?.Sequence ?? 0;
    }

    static IEnumerable<object> Reservations(LocalDmeHost host) =>
        ((IDictionary)typeof(LocalDmeHost).GetField("_reservations", HostInternals)!.GetValue(host)!).Values.Cast<object>();

    static int LiveReservations(LocalDmeHost host) =>
        Reservations(host).Count(r => !(bool)r.GetType().GetField("Invalidated")!.GetValue(r)!);

    static object OnlyReservation(LocalDmeHost host) => Reservations(host).Single();

    /// <summary>Queue one client event for the host's ordered event worker.</summary>
    static Task SendEvent(LocalDmeHost host, object reservation, string payload)
    {
        var events = typeof(LocalDmeHost).GetField("_events", HostInternals)!.GetValue(host)!;
        var writer = events.GetType().GetProperty("Writer")!.GetValue(events)!;
        var message = new { v = 2, request_id = Guid.NewGuid().ToString("N"), op = "event", payload_hex = payload };
        var item = Activator.CreateInstance(typeof(ValueTuple<,>).MakeGenericType(reservation.GetType(), typeof(object)), reservation, (object)message)!;
        var written = (bool)writer.GetType().GetMethod("TryWrite")!.Invoke(writer, new[] { item })!;
        Check(written, "Synthetic event was not queued");
        return Task.CompletedTask;
    }

    /// <summary>Loopback worker with numbered world frames, a replay journal and
    /// event replies keyed by request ID. It can break its stream, refuse
    /// subscriptions, or restart as another process.</summary>
    private sealed class ResumableGameplay : IAsyncDisposable
    {
        private readonly TcpListener _listener = new(IPAddress.Loopback, 0);
        private readonly CancellationTokenSource _stop = new();
        private readonly SemaphoreSlim _stream = new(1, 1);
        private readonly object _gate = new();
        private readonly List<JsonObject> _requests = new();
        private readonly List<JsonObject> _events = new();
        private readonly List<(ulong Sequence, string Line)> _journal = new();
        private readonly Task _loop;
        private readonly Task _producer;
        private StreamWriter _subscriber;
        private CancellationTokenSource _subscription;
        private int _epochNumber = 1;
        private int _answerAfter = 1;
        private readonly Dictionary<string, int> _attempts = new();
        private bool _refuse;
        private bool _configured, _selected, _noticesAsked;
        private bool _stopAfterRefusal;
        private readonly HashSet<string> _recorded = new();
        public GameplayBridge Client { get; }
        public string Epoch { get { lock (_gate) return $"synthetic-epoch-{_epochNumber:D4}"; } }
        public ulong Sequence { get; private set; }
        public int Replayed { get; private set; }
        public int Refusals { get; private set; }
        /// <summary>What the current process advertises. It refuses subscription options it does not list.</summary>
        public volatile string[] Capabilities = { "world_stream_resume_v1", "event_replay_v1" };
        public int UnansweredHellos;
        public Task HelloAnswered = Task.CompletedTask;
        public Func<JsonObject, Task> OnHello;
        public volatile bool RefusePositions;
        /// <summary>Optional match profiles; a process then admits only after it selected and configured one.</summary>
        public Func<JsonArray> Profiles;
        /// <summary>Shutting down: reserves are refused, and marked on what a subscriber that asked receives.</summary>
        public volatile bool Draining;
        /// <summary>The process still admits but refuses the next reserves as draining, before any notice.</summary>
        public volatile bool RefuseReservesAsDraining;
        /// <summary>The next reserves that are never answered, as from a process that is gone without closing them.</summary>
        public int UnansweredReserves;
        /// <summary>The next reserves that are recorded but answered too late to be heard.</summary>
        public int LateReserves;
        /// <summary>Releases are answered once this completes.</summary>
        public Task ReleasesAnswered = Task.CompletedTask;
        /// <summary>A configuration takes effect and is answered once this completes.</summary>
        public Task ConfigurationAnswered = Task.CompletedTask;
        /// <summary>The world step fails after this many frames on each stream, and the worker closes that
        /// stream; it still answers everything else. Null: steps never fail.</summary>
        public int? FailStepsAfter { get { lock (_gate) return _failStepsAfter; } set { lock (_gate) _failStepsAfter = value; } }
        private int? _failStepsAfter;
        private int _framesOnStream;
        /// <summary>No process is listening: every connection closes unanswered.</summary>
        public volatile bool Offline;

        public ResumableGameplay()
        {
            _listener.Start();
            Client = new GameplayBridge("127.0.0.1", ((IPEndPoint)_listener.LocalEndpoint).Port);
            _loop = RunAsync();
            _producer = ProduceAsync();
        }

        public List<JsonObject> Requests(string op) { lock (_gate) return _requests.Where(r => r["op"]!.GetValue<string>() == op).ToList(); }
        public int Count(string op) => Requests(op).Count;
        public List<JsonObject> EventAttempts() { lock (_gate) return _events.ToList(); }
        public void AnswerEventsAfterAttempts(int attempts) { lock (_gate) _answerAfter = attempts; }
        public void RefuseSubscriptions(bool refuse) { lock (_gate) _refuse = refuse; }

        /// <summary>Close the stream. Frames produced since the last delivered one
        /// are journaled but never written, as if lost in flight.</summary>
        public void DropStream(int lostFrames)
        {
            _stream.Wait();
            try
            {
                for (int i = 0; i < lostFrames; i++) Journal();
                _subscription?.Cancel();
                _subscriber = null;
            }
            finally { _stream.Release(); }
        }

        /// <summary>Close the stream of a process that keeps running but cannot replay what was missed.</summary>
        public void DropStreamAndFrames()
        {
            DropStream(lostFrames: 1);
            _stream.Wait();
            try { _journal.Clear(); }
            finally { _stream.Release(); }
        }

        /// <summary>The next refused resume also ends the process that refused it.</summary>
        public void StopAfterNextRefusal() { lock (_gate) _stopAfterRefusal = true; }

        public void Restart() => Restart(silent: false);

        /// <summary>The process is replaced without closing its stream, as when its host vanishes: the
        /// subscriber hears nothing more, while new requests reach the replacement.</summary>
        public void RestartSilently() => Restart(silent: true);

        void Restart(bool silent)
        {
            _stream.Wait();
            try
            {
                lock (_gate) { _epochNumber++; _attempts.Clear(); _recorded.Clear(); _configured = _selected = false; }
                Draining = RefuseReservesAsDraining = false;
                Sequence = 0;
                _journal.Clear();
                if (!silent) _subscription?.Cancel();
                _subscriber = null;
            }
            finally { _stream.Release(); }
        }

        string Frame(string requestId, ulong? sequence)
        {
            var frame = new JsonObject { ["v"] = 2, ["request_id"] = requestId, ["ok"] = true, ["error"] = null, ["messages"] = new JsonArray() };
            if (Capabilities.Contains("world_stream_resume_v1"))
                frame["world_stream"] = new JsonObject { ["epoch"] = Epoch, ["sequence"] = sequence ?? Sequence };
            if (Draining && _noticesAsked) frame["worker_draining"] = true;
            return frame.ToJsonString();
        }

        // Called with _stream held.
        string Journal()
        {
            Sequence++;
            var line = Frame("journal", Sequence);
            _journal.Add((Sequence, line));
            return line;
        }

        private async Task ProduceAsync()
        {
            try
            {
                while (true)
                {
                    await Task.Delay(100, _stop.Token);
                    await _stream.WaitAsync(_stop.Token);
                    try
                    {
                        if (_subscriber == null) continue; // Frames are produced only while subscribed.
                        if (FailStepsAfter is int frames && _framesOnStream++ >= frames)
                        {
                            _subscription?.Cancel();
                            _subscriber = null;
                            continue;
                        }
                        var line = Journal().Replace("\"journal\"", "\"" + _subscriberId + "\"");
                        try { await _subscriber.WriteLineAsync(line.AsMemory(), _stop.Token); }
                        catch (IOException) { _subscriber = null; }
                    }
                    finally { _stream.Release(); }
                }
            }
            catch (OperationCanceledException) { }
        }
        private string _subscriberId;

        private async Task RunAsync()
        {
            var connections = new List<Task>();
            try
            {
                while (true)
                {
                    var socket = await _listener.AcceptTcpClientAsync(_stop.Token);
                    connections.RemoveAll(task => task.IsCompleted);
                    connections.Add(AnswerAsync(socket));
                }
            }
            catch (OperationCanceledException) when (_stop.IsCancellationRequested) { }
            finally { await Task.WhenAll(connections); }
        }

        private async Task AnswerAsync(TcpClient socket)
        {
            using (socket)
            using (var stream = socket.GetStream())
            using (var reader = new StreamReader(stream))
            using (var writer = new StreamWriter(stream) { AutoFlush = true })
            {
                try
                {
                    if (Offline) return;
                    var request = JsonNode.Parse(await reader.ReadLineAsync(_stop.Token))!.AsObject();
                    string op = request["op"]!.GetValue<string>();
                    string id = request["request_id"]!.GetValue<string>();
                    var response = new JsonObject { ["v"] = 2, ["request_id"] = id, ["ok"] = true, ["error"] = null, ["messages"] = new JsonArray() };
                    lock (_gate) _requests.Add(request);
                    if (op == "hello")
                    {
                        if (Interlocked.Decrement(ref UnansweredHellos) >= 0) return;
                        await HelloAnswered.WaitAsync(_stop.Token);
                        response["capabilities"] = new JsonArray(new[] { "committed_loadout_selection_v1", "active_loadout_refresh_v1" }
                            .Concat(Capabilities).Select(capability => (JsonNode)JsonValue.Create(capability)).ToArray());
                        if (Profiles != null) response["match_profiles"] = Profiles();
                        if (OnHello != null) await OnHello(response);
                    }
                    if (op == "configure_match")
                    {
                        await ConfigurationAnswered.WaitAsync(_stop.Token);
                        lock (_gate) _configured = true;
                    }
                    if (op == "select_match_profile")
                    {
                        lock (_gate) _selected = true;
                        var profile = Profiles().Single(p => p!["profile_id"]!.GetValue<string>() == request["profile_id"]!.GetValue<string>())!;
                        response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone() };
                        foreach (string key in new[] { "profile_id", "game_type", "attacking_faction", "defending_faction" })
                            response["selected_match"]![key] = profile[key]!.DeepClone();
                    }
                    if (op == "release")
                    {
                        await ReleasesAnswered.WaitAsync(_stop.Token);
                        // A worker forgets the selected formation when its last player leaves.
                        lock (_gate) if (_recorded.Remove(request["reservation_id"]!.GetValue<string>()) && _recorded.Count == 0) _selected = false;
                    }
                    if (op == "reserve")
                    {
                        if (Interlocked.Decrement(ref UnansweredReserves) >= 0) await Task.Delay(Timeout.Infinite, _stop.Token);
                        string error;
                        lock (_gate) error = !_configured ? "match_not_configured" : Draining || RefuseReservesAsDraining ? "worker_draining" :
                            Profiles != null && !_selected ? "match_profile_not_selected" : null;
                        if (error != null) { response["ok"] = false; response["error"] = error; }
                        else
                        {
                            lock (_gate) _recorded.Add(request["reservation_id"]!.GetValue<string>());
                            if (Interlocked.Decrement(ref LateReserves) >= 0) await Task.Delay(Timeout.Infinite, _stop.Token);
                        }
                    }
                    if (op == "event")
                    {
                        bool answer;
                        lock (_gate)
                        {
                            _events.Add(request);
                            _attempts[id] = _attempts.GetValueOrDefault(id) + 1;
                            answer = _attempts[id] >= _answerAfter;
                        }
                        if (!answer) return; // Close unanswered, like a lost reply.
                    }
                    if (op == "subscribe_world")
                    {
                        await SubscribeAsync(request, writer);
                        return;
                    }
                    await writer.WriteLineAsync(response.ToJsonString().AsMemory(), _stop.Token);
                }
                catch (OperationCanceledException) { }
                catch (IOException) { }
            }
        }

        private async Task SubscribeAsync(JsonObject request, StreamWriter writer)
        {
            string id = request["request_id"]!.GetValue<string>();
            CancellationTokenSource ended;
            await _stream.WaitAsync(_stop.Token);
            try
            {
                bool refuse; lock (_gate) refuse = _refuse;
                string error = refuse ? "world_subscription_exists" : null;
                if (RefusePositions && request.ContainsKey("positions")) error = "invalid_subscription";
                foreach (var (option, capability) in new[] { ("positions", "world_stream_resume_v1"), ("resume", "world_stream_resume_v1"),
                    ("voice_groups", "voice_groups_v1"), ("control_plane", "control_plane_rebind_v1"), ("drain_notices", "worker_drain_v1") })
                    if (request.ContainsKey(option) && !Capabilities.Contains(capability)) error = "invalid_subscription";
                var resume = request["resume"];
                List<string> replay = new();
                ulong acknowledged = Sequence;
                if (error == null && resume != null)
                {
                    ulong after = resume["after"]!.GetValue<ulong>();
                    if (resume["epoch"]!.GetValue<string>() != Epoch || after > Sequence ||
                        (after < Sequence && (_journal.Count == 0 || _journal[0].Sequence > after + 1)))
                    { error = "world_resume_unavailable"; Refusals++; }
                    else
                    {
                        acknowledged = after;
                        replay = _journal.Where(f => f.Sequence > after).Select(f => f.Line.Replace("\"journal\"", "\"" + id + "\"")).ToList();
                    }
                }
                if (error != null)
                {
                    var refusal = new JsonObject { ["v"] = 2, ["request_id"] = id, ["ok"] = false, ["error"] = error, ["messages"] = new JsonArray() };
                    await writer.WriteLineAsync(refusal.ToJsonString().AsMemory(), _stop.Token);
                    lock (_gate) if (error == "world_resume_unavailable" && _stopAfterRefusal) { _stopAfterRefusal = false; Offline = true; }
                    return;
                }
                _noticesAsked = request["drain_notices"]?.GetValue<bool>() == true;
                await writer.WriteLineAsync(Frame(id, acknowledged).AsMemory(), _stop.Token);
                foreach (var line in replay) await writer.WriteLineAsync(line.AsMemory(), _stop.Token);
                Replayed += replay.Count;
                _subscription = ended = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
                _subscriber = writer;
                _subscriberId = id;
                _framesOnStream = 0;
            }
            finally { _stream.Release(); }
            // Hold the connection until the stream is dropped or the worker stops.
            try { await Task.Delay(Timeout.Infinite, ended.Token); }
            catch (OperationCanceledException) { }
            await _stream.WaitAsync();
            try { if (_subscriber == writer) _subscriber = null; }
            finally { _stream.Release(); }
        }

        public async ValueTask DisposeAsync()
        {
            _stop.Cancel();
            try { await Task.WhenAll(_loop, _producer).WaitAsync(AdmissionTimeout); }
            finally { _listener.Stop(); _stop.Dispose(); }
        }
    }
}
