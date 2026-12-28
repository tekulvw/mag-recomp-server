using System.Collections;
using System.Text.Json.Nodes;
using DotNetty.Common.Internal.Logging;
using Microsoft.Extensions.Logging;
using RT.Models.MAG;
using Server.Medius;

// A reward the lobby cannot store stays with the worker and is offered again and again. It may hold up the
// later rewards of its own character in the same match, whose order counts, but nothing else. Only a
// failing database stops a whole list.
static class RewardRefusalChecks
{
    public static void Never() => LeadershipProgressionChecks.RewardsRefusedForGoodHoldOneMatchOfACharacter();
    public static void NotNow() => LeadershipProgressionChecks.RewardsRefusedForNowAreStoredLater();
    public static void OlderWorker() => LeadershipProgressionChecks.RefusedRewardsOfAnOlderWorkerHoldOneMatch();
    public static void UnreadableReceipt() => LeadershipProgressionChecks.PostgresUnreadableReceiptHoldsOneMatch();
    public static void Drain() => LeadershipProgressionChecks.RewardBacklogDrainsPastRefusedRewards();
    public static void SharedList() => LeadershipProgressionChecks.ABlockedCharacterTakesOnlyItsShareOfTheList();
    public static void ManyBlocked() => LeadershipProgressionChecks.RefusedRewardsAreNotTriedAtTheSpeedOfABacklog();
    public static void FullList() => LeadershipProgressionChecks.RefusedRewardsThatFillTheListAreNamed();
}

internal static partial class LeadershipProgressionChecks
{
    /// <summary>The error lines about rewards, and only those logged as errors.</summary>
    sealed class ErrorLog : ILoggerProvider, ILogger
    {
        readonly List<string> _lines = new();
        public bool Enabled = true;
        public string[] Rewards { get { lock (_lines) return _lines.Where(line => line.StartsWith("Gameplay reward")).ToArray(); } }
        public ILogger CreateLogger(string categoryName) => this;
        public IDisposable BeginScope<TState>(TState state) => null;
        public bool IsEnabled(LogLevel logLevel) => Enabled && logLevel >= LogLevel.Error;
        public void Log<TState>(LogLevel logLevel, EventId eventId, TState state, Exception exception, Func<TState, Exception, string> formatter)
        { if (IsEnabled(logLevel)) lock (_lines) _lines.Add(formatter(state, exception)); }
        public void Dispose() { }
    }

    /// <summary>A store file whose commits fail when they would add a receipt that <see cref="Fails"/> picks.</summary>
    sealed class FailingCommitter : ICharacterStoreCommitter
    {
        readonly AtomicCharacterStoreCommitter _inner = new();
        public volatile Func<string, Exception> Fails;
        /// <summary>The change is written all the same, but its commit is reported as failed.</summary>
        public volatile bool Writes;
        public void WriteAtomically(string path, byte[] contents)
        {
            var failure = Fails?.Invoke(System.Text.Encoding.UTF8.GetString(contents));
            if (failure == null || Writes) _inner.WriteAtomically(path, contents);
            if (failure != null) throw failure;
        }
    }

    static Exception StoreConflict() => (Exception)Activator.CreateInstance(
        typeof(LocalCharacterStore).Assembly.GetType("Server.Medius.CharacterStoreConflictException")!, "Synthetic conflict", null)!;

    static LocalCharacterStore HostStore(LocalDmeHost host) =>
        (LocalCharacterStore)typeof(LocalDmeHost).GetField("_store", HostInternals)!.GetValue(host)!;
    static string StorePath(LocalCharacterStore store) =>
        (string)typeof(LocalCharacterStore).GetField("_path", HostInternals)!.GetValue(store)!;

    static string[] CommittedIds(FixtureBridge bridge) => bridge.Requests.Where(r => r["op"]!.GetValue<string>() == "progression_committed")
        .Select(r => r["reward_id"]!.GetValue<string>()).ToArray();

    sealed class RefusalFixture
    {
        public LocalDmeHost Host; public FixtureBridge Bridge; public RewardOutbox Outbox; public LocalCharacterStore Store;
        public FailingCommitter Committer; public ErrorLog Log; public JsonObject Alpha, Bravo; public uint AlphaId, BravoId;
        public void AddAlpha(string id, string kind = "enemy_killed", string fields = "") => Outbox.Add(Alpha, "alpha", AlphaId, id, kind, fields);
        /// <summary>The same for the match after it.</summary>
        public void AddAlphaNext(string id, string kind = "enemy_killed") => Outbox.Add(Alpha, "alpha", AlphaId, id, kind, match: "synthetic-match-456");
        public void AddBravo(string id) => Outbox.Add(Bravo, "bravo", BravoId, id);
        /// <summary>One list, as after the pause.</summary>
        public async Task Settle() { NoticeRewards(Host); Check(await SettleOnce(Host, Bridge), "The worker was not asked for its rewards"); }
        public void Left(string what, params string[] ids) =>
            Check(Outbox.Ids.SequenceEqual(ids), $"{what}: the worker still holds {string.Join(", ", Outbox.Ids)}");
    }

    static void WithRefusals(Func<RefusalFixture, Task> test, bool olderWorker = false, PostgresCharacterDatabase database = null)
    {
        var committer = new FailingCommitter();
        WithRewardOutbox(async (host, bridge, outbox, store) =>
        {
            var log = new ErrorLog();
            InternalLoggerFactory.DefaultFactory.AddProvider(log);
            try
            {
                await test(new RefusalFixture { Host = host, Bridge = bridge, Outbox = outbox, Store = store, Committer = committer, Log = log,
                    AlphaId = Character(store, "alpha"), BravoId = Character(store, "bravo"),
                    Alpha = await JoinFor(host, bridge, store, "alpha"), Bravo = await JoinFor(host, bridge, store, "bravo") });
            }
            finally { log.Enabled = false; }
        }, olderWorker ? null : Cohorts, committer, database);
    }

    public static void RewardsRefusedForGoodHoldOneMatchOfACharacter()
    {
        // alpha's reward "synthetic-bad" is refused between two good ones. The result of that match, rewards from
        // alpha's next match and bravo's come after them. Some reasons concern the character, so they refuse its
        // next match too, and one refuses everything it ever earned.
        void Case(string reason, Action<RefusalFixture> addBad, Func<RefusalFixture, Task> prepare = null, bool everyMatch = false,
            bool allRefused = false) => WithRefusals(async f =>
        {
            if (prepare != null) await prepare(f);
            int bravo = Experience(f.Store, "bravo");
            f.AddAlpha("synthetic-first");
            addBad(f);
            f.AddAlpha("synthetic-later");
            f.AddAlphaNext("synthetic-next");
            f.AddAlpha("synthetic-end", "match_minor_defeat");
            f.AddAlphaNext("synthetic-next-later");
            f.AddBravo("synthetic-bravo");
            var expected = new[] { "synthetic-first", "synthetic-bad", "synthetic-later", "synthetic-next", "synthetic-end", "synthetic-next-later" }
                .Where(id => (allRefused || id != "synthetic-first") && (everyMatch || allRefused || !id.StartsWith("synthetic-next"))).ToArray();
            await f.Settle();
            f.Left(reason, expected);
            Check(Experience(f.Store, "bravo") == bravo + 7, $"{reason}: another player's reward was not stored");
            Check(CommittedIds(f.Bridge).SequenceEqual(CommittedIds(f.Bridge).Distinct()), $"{reason}: a reward was confirmed twice");
            Check(!AsksAtOnce(f.Host), $"{reason}: a refused reward was offered again without a pause");

            // It is offered again every second, is logged once, and still holds up nobody else.
            f.AddBravo("synthetic-bravo-later");
            await f.Settle();
            await f.Settle();
            f.Left(reason + ", again", expected);
            // A character refused in every match has a line for each of them.
            string[] first = everyMatch || allRefused ? new[] { expected[0], "synthetic-next" } : new[] { expected[0] };
            Check(f.Log.Rewards.Length == first.Length && f.Log.Rewards.Zip(first).All(line => line.First.Contains($" reward={line.Second} ") &&
                line.First.Contains($" character={f.AlphaId} ") && line.First.Contains($" reason={reason};")),
                "The refusals were logged as: " + string.Join(" | ", f.Log.Rewards));

            // Minutes later it is logged again, and matches without a new refusal leave the table.
            var logged = (Dictionary<(string, uint, string), DateTime>)typeof(LocalDmeHost).GetField("_nextRefusedRewardLog", HostInternals)!.GetValue(f.Host)!;
            Check(logged.Count == first.Length && logged.Values.All(next => next > DateTime.UtcNow.AddMinutes(4)), "A refusal is logged more often than every few minutes");
            foreach (var key in logged.Keys.ToList()) logged[key] = DateTime.UtcNow;
            logged[("synthetic-gone", 999, "synthetic-match-000")] = DateTime.UtcNow;
            await f.Settle();
            Check(f.Log.Rewards.Length == 2 * first.Length && logged.Count == first.Length, "A lasting refusal was not logged again, or the log table grows");
        });

        // The admission does not fit the reward.
        void Wrong(string field, JsonNode value) => Case("admission-identity-mismatch", f =>
        {
            f.AddAlpha("synthetic-bad");
            f.Outbox.Change("synthetic-bad", reward => reward[field] = value);
        });
        Wrong("account_id", "bravo");
        Wrong("character_id", 999);
        Wrong("player_id", 999);
        Wrong("world_id", 999);
        Case("repair-rewards-disabled-at-admission", f => f.AddAlpha("synthetic-bad", "repair_units"));
        Case("assist-rewards-disabled-at-admission", f => f.AddAlpha("synthetic-bad", "enemy_kill_assist"));
        Case("extended-objectives-disabled-at-admission", f => f.AddAlpha("synthetic-bad", "bridges_destroyed"));
        Case("frago-support-disabled-at-admission", f => f.AddAlpha("synthetic-bad", "teammate_healed", ",\"frago\":true"));
        Case("frago-objectives-disabled-at-admission", f => f.AddAlpha("synthetic-bad", "charge_planted", ",\"frago\":true"));

        // The store refuses it.
        Case("match-reward-finalized", f => { f.AddAlpha("synthetic-result", "match_minor_defeat"); f.AddAlpha("synthetic-bad"); });
        Case("reward-receipt-mismatch", f => f.AddAlpha("synthetic-bad", "teammate_healed"), async f => { f.AddAlpha("synthetic-bad"); await f.Settle(); });
        Case("frago-bonus-unavailable", f => f.AddAlpha("synthetic-bad", "enemy_killed", ",\"frago\":true"));
        Case("invalid-authored-reward", f =>
        {
            f.AddAlpha("synthetic-bad", "teammate_healed");
            f.Outbox.Change("synthetic-bad", reward => reward["units"] = 60000);
        }, f =>
        {
            // One heal of this size is worth more than an experience total can hold.
            var catalog = LegacyCatalog();
            catalog["table"]!["Awards"]!["ExperienceToHealOtherRatio"] = 1000000;
            var store = HostStore(f.Host);
            store.ProgressionCatalog = Load(Path.GetDirectoryName(StorePath(store))!, catalog);
            return Task.CompletedTask;
        });
        Case("invalid-authored-leadership-reward", f => f.AddAlpha("synthetic-bad", "match_minor_defeat",
            ",\"leadership\":{\"role\":1,\"baseline\":{\"leadership_level\":1,\"nominations\":1,\"matches_since_last_command\":0}}"));
        Case("experience-overflow", f => f.AddAlpha("synthetic-bad"), f =>
        {
            // Room for the first reward, not for the second.
            string path = StorePath(HostStore(f.Host));
            var document = JsonNode.Parse(File.ReadAllBytes(path))!;
            var alpha = document["characters"]!.AsArray().Single(c => c!["account"]!.GetValue<string>() == "alpha")!;
            alpha["experience"] = int.MaxValue - 10; alpha["level"] = 3;
            File.WriteAllText(path, document.ToJsonString());
            return Task.CompletedTask;
        }, everyMatch: true);
        Case("character-not-owned", f => f.AddAlpha("synthetic-bad"), f =>
        {
            var name = f.Store.ReadForAccount("alpha").Single().Name;
            Check(f.Store.DeleteCharacterForAccount("alpha", f.AlphaId, name).Result == MagNetResult.Success, "Synthetic deletion failed");
            f.Store.Clock = () => DateTimeOffset.UtcNow.AddHours(2);
            Check(f.Store.PurgeCharacterForAdmin("alpha", name, true, Path.GetDirectoryName(StorePath(f.Store))).Applied, "Synthetic purge failed");
            return Task.CompletedTask;
        }, allRefused: true);
    }

    public static void RewardsRefusedForNowAreStoredLater()
    {
        void Fill(RefusalFixture f)
        {
            f.AddAlpha("synthetic-first"); f.AddAlpha("synthetic-bad"); f.AddAlpha("synthetic-later"); f.AddAlpha("synthetic-result", "match_minor_defeat");
            f.AddAlphaNext("synthetic-next");
            f.AddBravo("synthetic-bravo");
        }
        // Once the store takes them, the rewards of alpha's match arrive in their order, each once, the result last.
        async Task Recovered(RefusalFixture f)
        {
            await f.Settle();
            f.Left("After the recovery");
            var alpha = CommittedIds(f.Bridge).Where(id => id is not ("synthetic-bravo" or "synthetic-next")).ToArray();
            Check(alpha.SequenceEqual(new[] { "synthetic-first", "synthetic-bad", "synthetic-later", "synthetic-result" }),
                "One match's rewards were stored out of order: " + string.Join(", ", alpha));
            Check(Experience(f.Store, "alpha") == 28 && Experience(f.Store, "bravo") == 7, "A reward was lost or credited twice");
        }
        Func<string, Exception> With(string id, Func<Exception> failure) => contents => contents.Contains(id) ? failure() : null;

        // The store can't change this one character: a damaged row, or a race that is lost again and again.
        foreach (var failure in new Func<Exception>[] { () => new InvalidDataException("Synthetic damaged row"), StoreConflict })
            WithRefusals(async f =>
            {
                Fill(f);
                f.Committer.Fails = With("synthetic-bad", failure);
                await f.Settle();
                f.Left(failure().GetType().Name, "synthetic-bad", "synthetic-later", "synthetic-result");
                Check(f.Log.Rewards.Single().Contains($" reason={failure().GetType().Name}: {failure().Message};"), "The refusal was logged as: " + f.Log.Rewards.Single());
                f.Committer.Fails = null;
                await Recovered(f);
            });

        // The database fails: nothing behind the first failure is tried, and no character is blamed for it.
        foreach (var (failure, writes) in new (Func<Exception>, bool)[] {
            (() => new CharacterStoreUnavailableException("Synthetic outage"), false),
            (() => new CharacterStoreCommitUncertainException("Synthetic lost commit"), false),
            (() => new CharacterStoreCommitUncertainException("Synthetic lost commit"), true),
            (() => new IOException("Synthetic full disk"), false),
            (() => new UnauthorizedAccessException("Synthetic refusal"), false) })
            WithRefusals(async f =>
            {
                Fill(f);
                f.Committer.Writes = writes;
                f.Committer.Fails = With("synthetic-bad", failure);
                await f.Settle();
                f.Left(failure().GetType().Name, "synthetic-bad", "synthetic-later", "synthetic-result", "synthetic-next", "synthetic-bravo");
                Check(!AsksAtOnce(f.Host) && f.Log.Rewards.Length == 0, "A failing database was asked again at once, or a character was blamed for it");
                f.Committer.Fails = null;
                await Recovered(f);
            });

        // The store takes nothing from anyone until an operator acts.
        WithRefusals(async f =>
        {
            Fill(f);
            var store = HostStore(f.Host);
            var catalog = store.ProgressionCatalog;
            store.ProgressionCatalog = null;
            await f.Settle();
            Check(f.Outbox.Count == 6 && f.Log.Rewards.Length == 3 && f.Log.Rewards.All(line => line.Contains(" reason=progression-catalog-unavailable;")),
                "Without a catalog: " + string.Join(" | ", f.Log.Rewards));
            store.ProgressionCatalog = catalog;
            await Recovered(f);
        });
        WithRefusals(async f =>
        {
            // The store file is full of receipts for a match that still runs, so nothing can be dropped from it.
            f.AddBravo("synthetic-open");
            await f.Settle();
            string path = StorePath(HostStore(f.Host));
            byte[] before = File.ReadAllBytes(path);
            var document = JsonNode.Parse(before)!;
            var receipts = document["rewardReceipts"]!.AsObject();
            string receipt = receipts["synthetic-open"]!.ToJsonString();
            for (int i = 0, room = LocalCharacterStore.MaximumStoreBytes - document.ToJsonString().Length; room > receipt.Length; i++)
            {
                receipts[$"synthetic-full-{i}"] = JsonNode.Parse(receipt);
                room -= receipt.Length + $"\"synthetic-full-{i}\":,".Length;
            }
            File.WriteAllText(path, document.ToJsonString());
            f.AddAlpha("synthetic-alpha"); f.AddBravo("synthetic-bravo");
            await f.Settle();
            f.Left("A full store", "synthetic-alpha", "synthetic-bravo");
            Check(f.Log.Rewards.Length == 2 && f.Log.Rewards.All(line => line.Contains("open match rows hold")),
                "With a full store: " + string.Join(" | ", f.Log.Rewards));
            File.WriteAllBytes(path, before);
            await f.Settle();
            f.Left("After making room");
        });
    }

    /// <summary>A worker without separate match cohorts is settled within the world tick. The same rules hold there,
    /// and its next list always waits for the pause.</summary>
    public static void RefusedRewardsOfAnOlderWorkerHoldOneMatch() => WithRefusals(async f =>
    {
        f.AddAlpha("synthetic-first"); f.AddAlpha("synthetic-bad", "repair_units"); f.AddAlpha("synthetic-later");
        f.AddAlpha("synthetic-end", "match_minor_defeat"); f.AddAlphaNext("synthetic-next");
        for (int i = 0; i < 40; i++) f.AddBravo($"synthetic-bravo-{i}");
        foreach (int left in new[] { 16, 3, 3 })
        {
            await f.Settle();
            Check(f.Outbox.Count == left && !AsksAtOnce(f.Host), $"Expected {left} rewards and a pause, not {f.Outbox.Count}");
        }
        f.Left("An older worker", "synthetic-bad", "synthetic-later", "synthetic-end");
        Check(Experience(f.Store, "alpha") == 14 && Experience(f.Store, "bravo") == 280 && f.Log.Rewards.Length == 1, "A reward was lost, or the refusal was not logged once");
    }, olderWorker: true);

    /// <summary>A receipt that PostgreSQL holds but the lobby cannot read any more, met when the worker offers its reward again.</summary>
    public static void PostgresUnreadableReceiptHoldsOneMatch() => WithPostgres("postgres unreadable reward receipt", (database, connection) =>
    {
        var translate = typeof(PostgresCharacterDatabase).GetMethod("Translate", HostInternals)!;
        foreach (var unreadable in new Exception[] { new System.Text.Json.JsonException(), new InvalidCastException(), new OverflowException() })
            Check(translate.Invoke(database, new object[] { unreadable }) is InvalidDataException e && e.InnerException == unreadable && e.Message.Contains(unreadable.GetType().Name),
                $"{unreadable.GetType().Name} does not count as a damaged row");
        WithRefusals(async f =>
        {
            f.AddAlpha("synthetic-bad");
            f.Outbox.KeepsCommitted = true;
            await f.Settle();
            f.Outbox.KeepsCommitted = false;
            Sql(connection, "UPDATE mag.reward_receipts SET outcome = '\"synthetic\"'::jsonb WHERE reward_id = 'synthetic-bad'");
            f.AddAlpha("synthetic-later"); f.AddAlphaNext("synthetic-next"); f.AddBravo("synthetic-bravo");
            await f.Settle();
            f.Left("An unreadable receipt", "synthetic-bad", "synthetic-later");
            Check(f.Log.Rewards.Single().Contains(" reward=synthetic-bad ") && f.Log.Rewards.Single().Contains("reason=InvalidDataException: Character database holds an unreadable value (JsonException)."),
                "The unreadable receipt was logged as: " + f.Log.Rewards.Single());
            Check(Experience(f.Store, "alpha") == 14 && Experience(f.Store, "bravo") == 7, "Another reward was held up by an unreadable receipt");
        }, database: database);
    });

    /// <summary>A lasting refusal, or a reward whose owner is unknown, does not slow down a backlog.</summary>
    public static void RewardBacklogDrainsPastRefusedRewards()
    {
        foreach (bool unknown in new[] { false, true })
            WithRefusals(async f =>
            {
                f.AddAlpha("synthetic-bad", "repair_units");
                if (unknown) f.Outbox.Change("synthetic-bad", reward => reward["reservation_id"] = "synthetic-forgotten");
                for (int i = 0; i < 100; i++) f.AddBravo($"synthetic-bravo-{i}");
                NoticeRewards(f.Host);
                foreach (int left in new[] { 70, 39, 8 })
                {
                    Check(await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == left, $"Expected {left} rewards to be left, not {f.Outbox.Count}");
                    Check(AsksAtOnce(f.Host), $"A refused reward slowed down {left - 1} others");
                }
                Check(await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == 1, "The last, shorter list was not settled");
                Check(!AsksAtOnce(f.Host) && !await SettleOnce(f.Host, f.Bridge), "The refused reward was offered again without a pause");
                Check(Experience(f.Store, "bravo") == 700 && f.Log.Rewards.Length == 1, "A reward was lost, or the refusal was not logged once");
            });
    }

    /// <summary>Two hundred rewards wait behind a refused one, more than a list holds. A worker that shares out its
    /// list still offers everyone else's, and they are settled without a pause.</summary>
    public static void ABlockedCharacterTakesOnlyItsShareOfTheList() => WithRefusals(async f =>
    {
        f.Outbox.SharesTheList = true;
        f.AddAlpha("synthetic-bad", "repair_units");
        for (int i = 1; i < 200; i++) f.AddAlpha($"synthetic-alpha-{i}");
        for (int i = 0; i < 100; i++) f.AddBravo($"synthetic-bravo-{i}");
        NoticeRewards(f.Host);
        foreach (int left in new[] { 284, 268, 252, 236, 220, 204, 200 })
        {
            Check(await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == left, $"Expected {left} rewards to be left, not {f.Outbox.Count}");
            Check(AsksAtOnce(f.Host), $"A blocked character slowed down the others with {left} rewards left");
        }
        Check(await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == 200 && !AsksAtOnce(f.Host), "Only refused rewards were asked for again without a pause");
        Check(Experience(f.Store, "bravo") == 700 && CommittedIds(f.Bridge).All(id => id.StartsWith("synthetic-bravo-")), "A reward was lost or overtook a refused one");
    });

    /// <summary>A backlog is asked for ten times a second. Behind 31 blocked matches, each on its own place of the
    /// list, that must not try the same 31 rewards against the database every time.</summary>
    public static void RefusedRewardsAreNotTriedAtTheSpeedOfABacklog() => WithRefusals(async f =>
    {
        f.Outbox.SharesTheList = true;
        for (int i = 0; i < 31; i++) f.Outbox.Add(f.Alpha, "alpha", f.AlphaId, $"synthetic-bad-{i}", match: $"synthetic-match-1{i:00}");
        for (int i = 0; i < 20; i++) f.AddBravo($"synthetic-bravo-{i}");
        int refused = 0;
        f.Committer.Fails = contents =>
        {
            if (!contents.Contains("synthetic-bad-")) return null;
            Interlocked.Increment(ref refused);
            return new InvalidDataException("Synthetic damaged row");
        };
        NoticeRewards(f.Host);
        for (int left = 50; left >= 31; left--)
        {
            Check(await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == left, $"Expected {left} rewards to be left, not {f.Outbox.Count}");
            WaitWithRefusals(f.Host);
        }
        Check(refused == 31, $"31 refused rewards were tried {refused} times while 20 others were stored");
        // After a second they are tried again, and stored once that works.
        await f.Settle();
        Check(refused == 62 && f.Outbox.Count == 31, "The refused rewards were not tried again after a second");
        f.Committer.Fails = null;
        await f.Settle();
        Check(f.Outbox.Count == 0, "The refused rewards were not stored once that was possible");
    });
    /// <summary>Keeps the second in which refused rewards are not tried again from ending, however slow the test is.</summary>
    static void WaitWithRefusals(LocalDmeHost host) =>
        typeof(LocalDmeHost).GetField("_nextRefusedRewardTry", HostInternals)!.SetValue(host, DateTime.MaxValue);

    /// <summary>The limit of what the lobby can do: when all 32 rewards the worker lists wait
    /// for a refused one, later rewards are not seen until it is gone. That is logged, and the pause stays.</summary>
    public static void RefusedRewardsThatFillTheListAreNamed() => WithRefusals(async f =>
    {
        for (int i = 0; i < 32; i++) f.AddAlpha($"synthetic-alpha-{i}");
        f.AddBravo("synthetic-bravo");
        f.Committer.Fails = contents => contents.Contains("synthetic-alpha-0\"") ? new InvalidDataException("Synthetic damaged row") : null;
        for (int i = 0; i < 3; i++)
        {
            await f.Settle();
            Check(f.Outbox.Count == 33 && !AsksAtOnce(f.Host), "A list of refused rewards was asked for again without a pause");
        }
        Check(f.Log.Rewards.Count(line => line.StartsWith("Gameplay rewards blocked: ") && line.EndsWith("refused_characters=1 unknown_owners=0")) == 1 &&
            f.Log.Rewards.Length == 2, "The blocked list was logged as: " + string.Join(" | ", f.Log.Rewards));
        f.Committer.Fails = null;
        await f.Settle();
        Check(f.Outbox.Count == 1 && AsksAtOnce(f.Host) && await SettleOnce(f.Host, f.Bridge) && f.Outbox.Count == 0, "The rewards behind the list were not settled");
    });
}
