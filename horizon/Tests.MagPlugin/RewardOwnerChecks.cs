using System.Collections;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text.Json.Nodes;
using DotNetty.Common.Internal.Logging;
using Microsoft.Extensions.Logging;
using RT.Models.MAG;
using Server.Medius;

// The host remembers who each admission belonged to, so a reward that arrives after the player left
// still reaches its owner. These checks prove that the table empties again and drops no late reward.
static class RewardOwnerChecks
{
    public static void ManyJoins() => LeadershipProgressionChecks.RewardOwnersDoNotFillAWorld();
    public static void LateRewards() => LeadershipProgressionChecks.RewardOwnersOutlastLateRewards();
    public static void AbandonedReleases() => LeadershipProgressionChecks.AbandonedReleasesForgetTheirOwners();
    public static void Registry() => LeadershipProgressionChecks.RegistryRewardOwnersAreForgotten();
    public static void UnknownOwners() => LeadershipProgressionChecks.UnknownOwnersHoldUpNoOtherReward();

    internal sealed class CapturedLog : ILoggerProvider, ILogger
    {
        readonly List<string> _lines = new List<string>();
        public bool Enabled = true;
        public List<string> Lines(string prefix) { lock (_lines) return _lines.Where(line => line.StartsWith(prefix)).ToList(); }
        public ILogger CreateLogger(string categoryName) => this;
        public IDisposable BeginScope<TState>(TState state) => null;
        public bool IsEnabled(LogLevel logLevel) => Enabled;
        public void Log<TState>(LogLevel logLevel, EventId eventId, TState state, Exception exception, Func<TState, Exception, string> formatter)
        { if (Enabled) lock (_lines) _lines.Add(formatter(state, exception)); }
        public void Dispose() { }
    }
}

internal static partial class LeadershipProgressionChecks
{
    static IDictionary RewardOwners(LocalDmeHost host) =>
        (IDictionary)typeof(LocalDmeHost).GetField("_rewardOwners", HostInternals)!.GetValue(host)!;

    static void KeepRewardOwnersFor(LocalDmeHost host, TimeSpan retention)
    {
        typeof(LocalDmeHost).GetField("_rewardOwnerRetention", HostInternals)!.SetValue(host, retention);
        typeof(LocalDmeHost).GetField("_nextRewardOwnerCheck", HostInternals)!.SetValue(host, DateTime.MinValue);
    }

    static async Task MaintainUntil(LocalDmeHost host, Func<bool> condition, string message)
    {
        for (var waited = Stopwatch.StartNew(); !condition(); await Task.Delay(10))
        {
            Check(waited.Elapsed < TimeSpan.FromSeconds(10), message);
            await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
        }
    }

    /// <summary>A worker's reward outbox: a hello lists 32, a commit removes one.</summary>
    sealed class RewardOutbox
    {
        readonly List<JsonObject> _pending = new();
        /// <summary>How a hello fails, if it does: refused, or answered with something unusable.</summary>
        public volatile string FailHellos;
        public volatile bool RefuseReleases;
        /// <summary>Confirms a commit but goes on listing the reward.</summary>
        public volatile bool KeepsCommitted;
        /// <summary>Takes the commit of this reward, but the connection breaks before its answer.</summary>
        public volatile string LosesAnswerFor;
        /// <summary>Lists the oldest of each character and match, then the second oldest and so on. Otherwise the
        /// oldest of all, as workers did before.</summary>
        public volatile bool SharesTheList;
        IEnumerable<JsonObject> Listed => !SharesTheList ? _pending.Take(32) : _pending.Select((reward, position) => (reward, position))
            .GroupBy(r => (r.reward["character_id"]!.GetValue<uint>(), r.reward["match_id"]!.GetValue<string>()))
            .SelectMany(lane => lane.Select((r, depth) => (r.reward, r.position, depth)))
            .OrderBy(r => r.depth).ThenBy(r => r.position).Take(32).OrderBy(r => r.position).Select(r => r.reward);
        public int Count { get { lock (_pending) return _pending.Count; } }
        public string[] Ids { get { lock (_pending) return _pending.Select(r => r["reward_id"]!.GetValue<string>()).ToArray(); } }
        public void Change(string id, Action<JsonObject> change)
        { lock (_pending) change(_pending.Single(r => r["reward_id"]!.GetValue<string>() == id)); }

        public void Add(JsonObject reservation, string account, uint character, string id, string kind = "enemy_killed", string fields = "",
            string match = "synthetic-match-123")
        {
            var reward = RewardReply(kind, fields)["rewards"]![0]!.DeepClone().AsObject();
            foreach (string key in new[] { "reservation_id", "world_id", "player_id" }) reward[key] = reservation[key]!.DeepClone();
            reward["reward_id"] = id; reward["match_id"] = match; reward["account_id"] = account; reward["character_id"] = character;
            lock (_pending) _pending.Add(reward);
        }

        public JsonObject Answer(JsonObject request, JsonObject response)
        {
            string op = request["op"]!.GetValue<string>();
            if (op == "hello" && FailHellos == "unusable") { response["request_id"] = "synthetic-other-request"; return response; }
            if ((op == "hello" && FailHellos != null) || (op == "release" && RefuseReleases))
            { response["ok"] = false; response["error"] = "synthetic_refusal"; return response; }
            lock (_pending)
            {
                if (op == "progression_committed" && !KeepsCommitted)
                    _pending.RemoveAll(r => r["reward_id"]!.GetValue<string>() == request["reward_id"]!.GetValue<string>());
                if (op == "progression_committed" && LosesAnswerFor == request["reward_id"]!.GetValue<string>()) return null;
                response["rewards"] = new JsonArray(Listed.Select(r => (JsonNode)r.DeepClone()).ToArray());
            }
            return response;
        }
    }

    static void WithRewardOutbox(Func<LocalDmeHost, FixtureBridge, RewardOutbox, LocalCharacterStore, Task> test, string[] capabilities = null,
        ICharacterStoreCommitter committer = null, PostgresCharacterDatabase database = null) => WithDirectory(directory =>
    {
        var store = database != null ? LocalCharacterStore.ForPostgres(database) :
            new LocalCharacterStore(Path.Combine(directory, "characters.json"), committer ?? new AtomicCharacterStoreCommitter());
        store.ProgressionCatalog = Load(directory, LegacyCatalog());
        Create(store, "alpha", "Alpha");
        Create(store, "bravo", "Bravo");
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            var settings = Server.Medius.Program.Settings;
            int previousApp = settings.MagApplicationId;
            settings.MagApplicationId = 20231;
            try
            {
                var outbox = new RewardOutbox();
                await using var bridge = new FixtureBridge(capabilities ?? Array.Empty<string>()) { CustomizeReply = outbox.Answer };
                await using var host = new LocalDmeHost(bridge.Client, store);
                await MakeReady(host, bridge, 20231);
                await test(host, bridge, outbox, store);
            }
            finally { settings.MagApplicationId = previousApp; }
        }
    });

    static uint Character(LocalCharacterStore store, string account) => store.ReadForAccount(account).Single().Id;
    static int Experience(LocalCharacterStore store, string account) => store.ReadForAccount(account).Single().Experience ?? 0;

    /// <summary>More finished visits than the table holds. The world takes players again, and a
    /// reward from the last visit still reaches its owner.</summary>
    public static void RewardOwnersDoNotFillAWorld() => WithRewardOutbox(async (host, bridge, outbox, store) =>
    {
        KeepRewardOwnersFor(host, TimeSpan.FromMilliseconds(1));
        var log = new RewardOwnerChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            var alpha = MakeSession(store, 20231, "alpha", Character(store, "alpha"));
            async Task<JsonObject> Visit()
            {
                Check((await BeginJoin(host, alpha).WaitAsync(AdmissionTimeout)).Result == 0,
                    $"A join was refused with {RewardOwners(host).Count} earlier admissions remembered");
                var visit = bridge.Latest("reserve");
                await Release(host, visit).WaitAsync(AdmissionTimeout);
                bridge.Requests.Clear();
                return visit;
            }
            // A join takes a tenth of a second here, so copies of a real finished visit stand in for most of them.
            var first = await Visit();
            var owners = RewardOwners(host);
            var finished = owners[first["reservation_id"]!.GetValue<string>()]!;
            while (owners.Count < 4090)
            {
                var copy = typeof(object).GetMethod("MemberwiseClone", HostInternals)!.Invoke(finished, null)!;
                string id = Guid.NewGuid().ToString("N");
                copy.GetType().GetField("Id")!.SetValue(copy, id);
                owners.Add(id, copy);
            }
            while (owners.Count < 4096) await Visit();
            // Nothing has been forgotten yet: the refusal is a "not now", and it says why.
            Check((await BeginJoin(host, alpha).WaitAsync(AdmissionTimeout)).Result == 6, "A full table did not hold the join");
            int refusals = log.Lines("Gameplay join held: reason=reward_owner_capacity").Count;
            for (int i = 0; i < 50 && RewardOwners(host).Count > 0; i++)
            {
                await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
                await Task.Delay(20);
            }
            var last = await Visit();
            Check(refusals == 1, "A join refused for a full table was not logged");
            int before = Experience(store, "alpha");
            outbox.Add(last, "alpha", Character(store, "alpha"), "synthetic-last-visit");
            typeof(LocalDmeHost).GetField("_rewardRetry", HostInternals)!.SetValue(host, true);
            await MaintainUntil(host, () => outbox.Count == 0, "The reward from the last visit was not committed");
            Check(Experience(store, "alpha") > before, "The reward from the last visit did not reach its owner");
            await MaintainUntil(host, () => RewardOwners(host).Count == 0, "Settled admissions were not forgotten");
        }
        finally { log.Enabled = false; }
    });

    /// <summary>What keeps a player who left: a live reservation, the time in which their last effects can
    /// still earn something, and a worker that has more rewards waiting than it can list at once.</summary>
    public static void RewardOwnersOutlastLateRewards() => WithRewardOutbox(async (host, bridge, outbox, store) =>
    {
        var alpha = MakeSession(store, 20231, "alpha", Character(store, "alpha"));
        var bravo = MakeSession(store, 20231, "bravo", Character(store, "bravo"));
        async Task<JsonObject> Join(MagMlsSession session)
        {
            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Synthetic admission failed");
            return bridge.Latest("reserve");
        }
        string Id(JsonObject reservation) => reservation["reservation_id"]!.GetValue<string>();
        int Hellos() => bridge.Requests.Count(r => r["op"]!.GetValue<string>() == "hello");

        var staying = await Join(bravo);
        var left = await Join(alpha);
        await Release(host, left).WaitAsync(AdmissionTimeout);
        int hellos = Hellos();
        for (int i = 0; i < 20; i++)
        {
            await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
            await Task.Delay(5);
        }
        Check(RewardOwners(host).Contains(Id(left)) && Hellos() == hellos,
            "A player was forgotten at once, or the worker was asked before it could matter");

        // The entry is due, but the worker's answer says nothing about its rewards: the entry stays, and the
        // worker is not asked again at once.
        var owner = RewardOwners(host)[Id(left)]!;
        owner.GetType().GetField("ReleaseSettled")!.SetValue(owner, DateTime.UtcNow.AddMinutes(-6));
        foreach (string failure in new[] { "refused", "unusable" })
        {
            outbox.FailHellos = failure;
            hellos = Hellos();
            typeof(LocalDmeHost).GetField("_nextRewardOwnerCheck", HostInternals)!.SetValue(host, DateTime.MinValue);
            await MaintainUntil(host, () => Hellos() > hellos, "The worker was not asked for its rewards");
            for (int i = 0; i < 20; i++)
            {
                await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
                await Task.Delay(5);
            }
            await ((Task)typeof(LocalDmeHost).GetField("_rewardOwnerWorker", HostInternals)!.GetValue(host)!).WaitAsync(AdmissionTimeout);
            Check(RewardOwners(host).Contains(Id(left)), $"A player was forgotten without the worker's answer: {failure}");
            Check(Hellos() == hellos + 1, "The worker was asked again before the next check was due");
        }
        outbox.FailHellos = null;

        // Forty of the remaining player's rewards come first, so the late one is not in the worker's first lists.
        for (int i = 0; i < 40; i++) outbox.Add(staying, "bravo", Character(store, "bravo"), $"synthetic-staying-{i}");
        outbox.Add(left, "alpha", Character(store, "alpha"), "synthetic-late");
        int before = Experience(store, "alpha");
        KeepRewardOwnersFor(host, TimeSpan.FromMilliseconds(1));
        for (int i = 0; i < 20; i++)
        {
            await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
            await Task.Delay(5);
        }
        // A reply or world frame that lists rewards starts their settlement.
        typeof(LocalDmeHost).GetField("_rewardRetry", HostInternals)!.SetValue(host, true);
        await MaintainUntil(host, () => outbox.Count == 0, "The rewards were not all committed: the late one lost its owner");
        Check(Experience(store, "alpha") > before, "The late reward did not reach its owner");
        await MaintainUntil(host, () => !RewardOwners(host).Contains(Id(left)), "The player who left was never forgotten");
        Check(RewardOwners(host).Contains(Id(staying)), "A player who is still in the match was forgotten");
    });

    /// <summary>A worker that keeps refusing a release has no such player any more. The lobby gives up on the
    /// release, and the player is then forgotten like any other. A reward for an unknown player is named in the log.</summary>
    public static void AbandonedReleasesForgetTheirOwners() => WithRewardOutbox(async (host, bridge, outbox, store) =>
    {
        var alpha = MakeSession(store, 20231, "alpha", Character(store, "alpha"));
        Check((await BeginJoin(host, alpha).WaitAsync(AdmissionTimeout)).Result == 0, "Synthetic admission failed");
        outbox.RefuseReleases = true;
        await Release(host, bridge.Latest("reserve")).WaitAsync(AdmissionTimeout);
        KeepRewardOwnersFor(host, TimeSpan.FromMilliseconds(1));
        var releases = (IDictionary)typeof(LocalDmeHost).GetField("_pendingReleases", HostInternals)!.GetValue(host)!;
        var pending = releases.Values.Cast<object>().Single();
        for (int i = 0; i < 20; i++)
        {
            await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
            await Task.Delay(5);
        }
        Check(RewardOwners(host).Count == 1, "A player was forgotten while their release was still being asked for");

        pending.GetType().GetField("FirstRejected")!.SetValue(pending, DateTime.UtcNow - LocalDmeHost.RejectedReleaseAbandonAfter);
        pending.GetType().GetField("NextAttempt")!.SetValue(pending, DateTime.MinValue);
        await MaintainUntil(host, () => releases.Count == 0, "The refused release was never given up");
        await MaintainUntil(host, () => RewardOwners(host).Count == 0, "A player whose release was given up was never forgotten");

        var log = new RewardOwnerChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            Check(Parse(RewardReply("enemy_killed", ""), out var unknown), "Synthetic reward rejected by bridge codec");
            await InvokeHost(host, "SettleRewardsAsync", unknown);
            Check(log.Lines("Gameplay reward rejected: ").Single().EndsWith("unknown owner reservation=synthetic-reservation"),
                "A reward for an unknown player was not named in the log");
        }
        finally { log.Enabled = false; }
    });

    /// <summary>A reward whose owner is unknown stays with the worker, and every other reward in the list is
    /// settled, also next to one with a wrong identity.</summary>
    public static void UnknownOwnersHoldUpNoOtherReward() => WithRewardOutbox(async (host, bridge, outbox, store) =>
    {
        var visits = new Dictionary<string, JsonObject>();
        foreach (string account in new[] { "alpha", "bravo" })
        {
            Check((await BeginJoin(host, MakeSession(store, 20231, account, Character(store, account))).WaitAsync(AdmissionTimeout)).Result == 0,
                "Synthetic admission failed");
            visits[account] = bridge.Latest("reserve");
        }
        void Add(string account, string id, string claimed = null) =>
            outbox.Add(visits[account], claimed ?? account, Character(store, account), id);
        var stranger = visits["alpha"].DeepClone().AsObject();
        stranger["reservation_id"] = "synthetic-forgotten";
        var log = new RewardOwnerChecks.CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        try
        {
            outbox.Add(stranger, "alpha", Character(store, "alpha"), "synthetic-unknown");
            Add("alpha", "synthetic-alpha");
            Add("bravo", "synthetic-bravo");
            var before = visits.Keys.ToDictionary(account => account, account => Experience(store, account));
            typeof(LocalDmeHost).GetField("_rewardRetry", HostInternals)!.SetValue(host, true);
            await MaintainUntil(host, () => outbox.Count == 1, "An unknown owner held up the other players' rewards");
            var gained = visits.Keys.Select(account => Experience(store, account) - before[account]).ToArray();
            Check(gained[0] > 0 && gained[0] == gained[1], "A known player did not get exactly one reward");

            // The worker keeps offering it, and later rewards still get past it.
            Add("bravo", "synthetic-bravo-later");
            await MaintainUntil(host, () => outbox.Count == 1, "A waiting unknown owner held up a later reward");

            Check(log.Lines("Gameplay reward rejected: ").Single().EndsWith("rewards=1 unknown owner reservation=synthetic-forgotten"),
                "The unknown owner was not named in the log exactly once");

            Add("bravo", "synthetic-bravo-wrong", "alpha");
            Add("alpha", "synthetic-alpha-last");
            await MaintainUntil(host, () => outbox.Count == 2, "A reward under another account held up the one behind it");
            Check(outbox.Ids.SequenceEqual(new[] { "synthetic-unknown", "synthetic-bravo-wrong" }) &&
                log.Lines("Gameplay reward not committed: ").Single().Contains("reason=admission-identity-mismatch"),
                "A reward under another account was settled, or its refusal was not logged");
        }
        finally { log.Enabled = false; }
    });

    /// <summary>The same in a configured registry, for a solo player and both members of a party.</summary>
    public static void RegistryRewardOwnersAreForgotten() => WithDirectory(directory =>
    {
        int previous = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try { Run().GetAwaiter().GetResult(); }
        finally { Server.Medius.Program.Settings.MagApplicationId = previous; }

        async Task Run()
        {
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
            foreach (var (account, faction) in new[] { ("alpha", (byte)0), ("bravo", (byte)0), ("charlie", (byte)1) })
                Check(store.CreateForAccount(new MagCreateCharacterRequest { AccountName = account, Faction = faction, UniverseId = 26, NpId = new byte[36] },
                    account).Result == MagNetResult.Success, "Synthetic character creation failed");
            await using var worker = new RegistryWorker("first") { SupportsParties = true };
            var config = new JsonObject { ["format"] = "mag_world_registry_v1", ["application_id"] = 20231, ["client_address"] = "192.0.2.9",
                ["client_tcp_port"] = 12073, ["party_invite_seconds"] = 30, ["workers"] = new JsonArray(new JsonObject {
                    ["worker_id"] = "first", ["worker_host"] = "127.0.0.1", ["worker_port"] = worker.Port, ["minimum_players"] = 3,
                    ["maximum_players"] = 3, ["minimum_players_per_team"] = new JsonArray(1, 1), ["draining"] = false }) };
            await using var registry = new MagWorldRegistry(MagWorldRegistryConfig.Parse(config.ToJsonString()), store);
            await registry.InitializeAsync();
            var host = (LocalDmeHost)((IEnumerable)typeof(MagWorldRegistry).GetField("_slots", HostInternals)!.GetValue(registry)!)
                .Cast<object>().Select(s => s.GetType().GetField("Host")!.GetValue(s)!).Single();
            async Task Until(Func<bool> condition, string message)
            {
                for (var waited = Stopwatch.StartNew(); !condition(); await Task.Delay(10))
                {
                    Check(waited.Elapsed < TimeSpan.FromSeconds(12), message);
                    await registry.TickAsync();
                }
            }

            MagMlsSession Session(string account) => MakeSession(store, 20231, account, Character(store, account));
            var (leader, member, solo) = (Session("alpha"), Session("bravo"), Session("charlie"));
            var inbox = new[] { "alpha", "bravo", "charlie" }.ToDictionary(account => account, _ => new ConcurrentQueue<MagMessage>());
            registry.RegisterPartySession(leader, () => true, inbox["alpha"].Enqueue, null);
            registry.RegisterPartySession(member, () => true, inbox["bravo"].Enqueue, null);
            Check(registry.RoutePartyMembership(leader, new MagRetailPartyInvite { Inviter = leader.AccountId, Invitee = member.AccountId }), "Party invite failed");
            uint party = inbox["bravo"].OfType<MagRetailPartyInvite>().Single().PartyId;
            Check(registry.RoutePartyMembership(member, new MagRetailPartyInviteResponse
                { PartyId = party, Inviter = leader.AccountId, Responder = member.AccountId }), "Party answer failed");
            registry.QueueJoin(leader, new MagRetailJoinGameRequest { TransactionId = 2, Preference = 1, Value = 2, PartyId = party }, inbox["alpha"].Enqueue, () => true);
            registry.QueueJoin(solo, new MagRetailJoinGameRequest { TransactionId = 3, Preference = 1, Value = 2 }, inbox["charlie"].Enqueue, () => true);
            await Until(() => inbox.Values.All(queue => queue.OfType<MagJoinGameResponse>().Any(r => r.Result == 0)), "The party and its opponent were not admitted");
            Check(RewardOwners(host).Count == 3, "An admitted player has no reward owner");

            var members = worker.Requests.Last(r => r["op"]!.GetValue<string>() == "reserve_party")["members"]!.AsArray();
            var reservation = members.Select(m => m!.AsObject()).Single(m => m["account_id"]!.GetValue<uint>() == Character(store, "bravo")).DeepClone().AsObject();
            reservation["world_id"] = (uint)host.World.WorldId;
            foreach (var admitted in ((IDictionary)typeof(LocalDmeHost).GetField("_reservations", HostInternals)!.GetValue(host)!).Values.Cast<object>().ToArray())
                await InvokeHost(host, "ReleaseAsync", admitted);
            await Until(() => ((IDictionary)typeof(LocalDmeHost).GetField("_pendingReleases", HostInternals)!.GetValue(host)!).Count == 0, "The releases were not acknowledged");
            Check(RewardOwners(host).Count == 3, "A player was forgotten as soon as they left");

            int before = Experience(store, "bravo");
            var outbox = new RewardOutbox();
            outbox.Add(reservation, "bravo", Character(store, "bravo"), "synthetic-party-late");
            await worker.PublishAsync(outbox.Answer(new JsonObject { ["op"] = "hello" }, CohortReply()));
            await Until(() => Experience(store, "bravo") > before, "A party member's late reward did not reach its owner");
            KeepRewardOwnersFor(host, TimeSpan.FromMilliseconds(1));
            await Until(() => RewardOwners(host).Count == 0, "Players who left a registry world were never forgotten");
        }
    });
}
