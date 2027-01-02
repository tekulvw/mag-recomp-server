using System.Collections.Concurrent;
using System.Diagnostics;
using System.Net;
using System.Security.Cryptography;
using System.Text.Json;
using System.Xml.Linq;
using Npgsql;
using RT.Models.MAG;
using Server.Medius;

internal static partial class LeadershipProgressionChecks
{
    // Advance just the refresh loop. HTTP and database deadlines stay real.
    sealed class RefreshClock : TimeProvider
    {
        readonly BlockingCollection<(TimeSpan Delay, Action Fire)> _timers = new();
        long _ticks;
        public override long TimestampFrequency => TimeSpan.TicksPerSecond;
        public override long GetTimestamp() => Interlocked.Read(ref _ticks);
        public override ITimer CreateTimer(TimerCallback callback, object state, TimeSpan dueTime, TimeSpan period)
        {
            _timers.Add((dueTime, () => callback(state)));
            return new Timer(_ => { });
        }

        public void Advance(int seconds, int extra = 0)
        {
            Check(_timers.TryTake(out var timer, 5000) && timer.Delay == TimeSpan.FromSeconds(seconds),
                $"Expected refresh after {seconds}s, got {timer.Delay}");
            Interlocked.Add(ref _ticks, TimeSpan.FromSeconds(seconds + extra).Ticks);
            timer.Fire();
            Check(SpinWait.SpinUntil(() => _timers.Count > 0, TimeSpan.FromSeconds(8)), "Refresh failed to reschedule");
        }
    }

    // Exercise the real listener with synthetic labels, including the full
    // number of fields on a retail page.
    sealed class PercentilePage : IDisposable
    {
        readonly MagCareerEndpoint _endpoint;
        readonly HttpClient _http = new(new HttpClientHandler { UseProxy = false, UseCookies = false });
        readonly ConcurrentQueue<string> _logs = new();
        readonly TaskCompletionSource<string> _refresh = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public int Logged(string message) => _logs.Count(l => l.Contains(message));

        public PercentilePage(LocalCharacterStore store, TimeProvider clock = null)
        {
            var labels = JsonSerializer.SerializeToUtf8Bytes(new {
                characters = Enumerable.Range(1, 130).ToDictionary(id => id, id => $"stat{id}"),
                extras = new[] { "one", "two", "three", "four" },
                weapons = Enumerable.Range(0, 113).Select(item => new {
                    item, names = Enumerable.Range(0, 4).Select(i => $"item{item}.{i}")
                })
            });
            using var signer = ECDsa.Create(ECCurve.NamedCurves.nistP256);
            var verifier = new MagPortalTicketVerifier(new Dictionary<byte, byte[]> { [2] = signer.ExportSubjectPublicKeyInfo() }, "local-test");
            _endpoint = new MagCareerEndpoint(IPAddress.Loopback, 0, store, labels, verifier, line =>
            {
                _logs.Enqueue(line);
                if (line.StartsWith("MAG career percentiles ready") || line.Contains("percentiles unavailable"))
                    _refresh.TrySetResult(line);
            }, timeProvider: clock);
            _http.BaseAddress = new Uri($"http://127.0.0.1:{_endpoint.Start()}/");
            long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            var ticket = PortalTicketChecks.Sign(signer, PortalTicketChecks.Unsigned(2, now - 10, now + 600, 99,
                new byte[16], "local-test", "Alpha"));
            using var login = _http.PostAsync("account/SP_Login_Submit_MAG.do", new ByteArrayContent(ticket)).GetAwaiter().GetResult();
            login.EnsureSuccessStatusCode();
            _http.DefaultRequestHeaders.Add("Cookie", login.Headers.GetValues("Set-Cookie").Single().Split(';')[0]);
        }

        public void Ready(int count)
        {
            string status = _refresh.Task.WaitAsync(TimeSpan.FromSeconds(75)).GetAwaiter().GetResult();
            Check(status.EndsWith($"ready characters={count}"), status);
        }

        public void ExpectFailure(string reason)
        {
            string status = _refresh.Task.WaitAsync(TimeSpan.FromSeconds(75)).GetAwaiter().GetResult();
            Check(status.EndsWith($"unavailable reason={reason} fallback=0"), status);
        }

        public void CheckFallback()
        {
            Check(Read()["stat14"] == 0 && Read()["stat14"] == 0 &&
                _logs.Count(l => l.Contains("percentiles unavailable")) == 1, "Fallback was not zero or repeated its warning");
        }

        public Dictionary<string, int> Read(int family = 0) =>
            Fields(family).ToDictionary(p => p.Key, p => p.Value.Rank);

        public Dictionary<string, (int Value, int Rank)> Fields(int family = 0)
        {
            var bytes = _http.GetByteArrayAsync($"stats/Stats_CareerStatsByID.do?PlayerID=1&gameMode={family}").GetAwaiter().GetResult();
            Check(bytes.Length <= 65536, "Oversized career reply");
            var rows = XElement.Parse(System.Text.Encoding.UTF8.GetString(bytes)).Descendants("stat")
                .ToDictionary(e => (string)e.Attribute("name"), e => (Value: (int)e, Rank: (int)e.Attribute("percentile")));
            Check(rows.Count == (family < 2 ? 134 : 452) && rows.Values.All(v => v.Rank is >= 0 and <= 99), "Invalid percentile page");
            return rows;
        }

        public void Dispose()
        {
            _http.Dispose();
            _endpoint.Dispose();
        }
    }

    public static void KillDeath() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "stats.json"), new Character212Checks.SyntheticCommitter())
            { CareerStatisticsEnabled = true };
        foreach (string name in new[] { "Alpha", "Bravo", "Charlie", "Delta" })
            Create(store, name.ToLowerInvariant(), name);
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [89] = 1, [14] = 1, [16] = 8, [17] = 2 }));
        store.ApplyStatistics("bravo", 2, "second", new(1, new() { [89] = 1, [14] = 2, [16] = 16 }));
        store.ApplyStatistics("charlie", 3, "third", new(2, new() { [89] = 1, [14] = 12501, [16] = 100000 }));
        store.ApplyStatistics("delta", 4, "fourth", new(3, new() { [89] = 1 }));
        using var page = new PercentilePage(store);
        page.Ready(4);
        foreach (int family in new[] { 0, 1 })
            Check(page.Fields(family)["stat32"] == (1250, 33), "1/8, equal fractions and suicides");
        // 12501/100000 and 1/8 have the same wire value. Only the former beats 2/16.
        store.ApplyStatistics("alpha", 1, "another", new(4, new() { [14] = 12500, [16] = 99992 }));
        Check(page.Fields()["stat32"] == (1250, 66), "Rank before truncation, excluding stale self");
        Check(!store.ReadCharacter("alpha", 1).CareerStatistics.ContainsKey(32) &&
            store.ApplyStatistics("alpha", 1, "bad", new(0, new() { [32] = 123 })).Result != MagNetResult.Success,
            "Ratio must never be persisted");

        int Ratio(long kills, long deaths)
        {
            var character = new StoredCharacter { Career = new CareerTotals() };
            var mode = character.Career.Modes[0] = new();
            if (kills > 0) mode[14] = kills;
            if (deaths > 0) mode[16] = deaths;
            return (int)XElement.Parse(MagCareerEndpoint.Render(character, new Dictionary<byte, string> { [32] = "ratio" }))
                .Descendants("stat").Single();
        }
        Check(Ratio(0, 0) == 0 && Ratio(5, 0) == 50000 && Ratio(0, 1) == 0 && Ratio(2, 3) == 6666 &&
            Ratio(long.MaxValue, 1) == int.MaxValue && Ratio(long.MaxValue - 1, long.MaxValue) == 9999,
            "Zero deaths, fixed point or overflow");
    });

    public static void KillDeathPrecision() => WithPostgres("kill death precision", (database, connection) =>
    {
        var store = LocalCharacterStore.ForPostgres(database);
        store.CareerStatisticsEnabled = true;
        foreach (string name in new[] { "Alpha", "Bravo", "Charlie", "Delta", "Echo" })
            Create(store, name.ToLowerInvariant(), name);
        // The first two fractions differ by one in their cross products.
        Sql(connection, """
            INSERT INTO mag.career_totals(character_id,totals) VALUES
              (1,'{"modes":{"0":{"89":1,"14":9223372036854775806,"16":9223372036854775807}}}'),
              (2,'{"modes":{"1":{"89":1,"14":9223372036854775805,"16":9223372036854775806}}}'),
              (3,'{"modes":{"2":{"89":1,"14":1}}}'),
              (4,'{"modes":{"3":{"89":1}}}'),
              (5,'{"modes":{"4":{"89":1,"14":1,"16":9223372036854775807}}}');
            """);
        using var page = new PercentilePage(store);
        page.Ready(5);
        Check(page.Fields()["stat32"] == (9999, 75), "Rank before counter saturation or floating point conversion");
        Sql(connection, """
            UPDATE mag.career_totals SET totals='{"modes":{"0":{"89":1,"14":1,"16":9223372036854775806}}}'
              WHERE character_id=1;
            """);
        Check(page.Fields(1)["stat32"] == (0, 50), "A positive ratio below wire precision still outranks two peers");
    });

    public static void PercentileBoundaries() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "stats.json"), new Character212Checks.SyntheticCommitter())
            { CareerStatisticsEnabled = true };
        Create(store, "alpha", "Alpha");
        using var empty = new PercentilePage(store);
        empty.Ready(0);
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [89] = 1, [14] = 1, [16] = 4, [19] = 2 },
            new() { [5] = new[] { 1, 3, 1 }, [6] = new[] { 0, 1, 2 }, [7] = new[] { 0, 0, 1 } }));
        Check(empty.Read()["stat14"] == 0, "Empty population");
        using (var lone = new PercentilePage(store))
        {
            lone.Ready(1);
            Check(lone.Read().Values.All(v => v == 0) && lone.Read(7).Values.All(v => v == 0), "Lone character");
        }
        Create(store, "bravo", "Bravo");
        Create(store, "charlie", "Charlie");
        Create(store, "delta", "Delta");
        Create(store, "echo", "Echo");
        Create(store, "foxtrot", "Foxtrot");
        store.ApplyStatistics("bravo", 2, "second", new(1, new() { [89] = 1, [14] = 1, [16] = 2, [19] = 3 },
            new() { [5] = new[] { 1, 6, 2 } }));
        store.ApplyStatistics("charlie", 3, "third", new(2, new() { [89] = 1, [14] = 2, [16] = 3, [19] = 1 },
            new() { [5] = new[] { 1, 2, 1 } }));
        store.ApplyStatistics("delta", 4, "fourth", new(3, new() { [89] = 1, [14] = 9, [16] = 1, [19] = 2 }));
        store.ApplyStatistics("echo", 5, "left", new(4, new() { [14] = 5 }));
        store.ApplyStatistics("foxtrot", 6, "deleted", new(4, new() { [89] = 1, [14] = 4 }));
        Check(store.DeleteCharacterForAccount("foxtrot", 6, "Foxtrot").Result == MagNetResult.Success, "Synthetic delete");
        using var page = new PercentilePage(store);
        page.Ready(4);
        var ranks = page.Read();
        var weapons = page.Fields(2);
        Check(ranks["stat14"] == 0 && ranks["stat16"] == 99 && ranks["stat19"] == 33 && ranks["stat89"] == 0 &&
            ranks["stat32"] == 0 && ranks["one"] == 0 && weapons["item5.3"] == (3333, 33) &&
            weapons["item6.3"] == (10000, 99) && weapons["item7.3"] == (0, 0), "Ties, floor, accuracy or direction");
        // Fresh totals must never outrank the same player's stale sample.
        store.ApplyStatistics("alpha", 1, "another", new(4, new() { [14] = 2, [19] = 1, [28] = 1 },
            new() { [5] = new[] { 0, 7, 0 } }));
        ranks = page.Read();
        Check(ranks["stat14"] == 66 && ranks["stat19"] == 33 && ranks["stat28"] == 99 && ranks["stat32"] == 66 &&
            page.Read(3)["item5.3"] == 33, "Changed totals or stale self exclusion");
    });

    public static void PercentileIsolation() => WithPostgres("percentile isolation", (database, connection) => WithDirectory(directory =>
    {
        // A single gameplay slot makes borrowing it for a refresh observable.
        using var limited = new PostgresCharacterDatabase(new NpgsqlConnectionStringBuilder(connection) {
            MaxPoolSize = 1, Timeout = 1, CommandTimeout = 3, ApplicationName = "percentile-check"
        }.ConnectionString);
        var store = LocalCharacterStore.ForPostgres(limited);
        store.CareerStatisticsEnabled = true;
        Create(store, "alpha", "Alpha");
        Create(store, "bravo", "Bravo");
        // Only the gameplay pool has been opened so far.
        Sql(connection, """INSERT INTO mag.career_totals(character_id,totals) VALUES (1,'{"modes":{"0":{"14":4,"89":1}}}')""");
        store.ProgressionCatalog = Load(directory, Catalog());
        using var blocker = new NpgsqlConnection(connection);
        blocker.Open();
        using var tx = blocker.BeginTransaction();
        using (var hold = new NpgsqlCommand("LOCK TABLE mag.career_totals IN ACCESS EXCLUSIVE MODE", blocker, tx))
            hold.ExecuteNonQuery();
        using var page = new PercentilePage(store);
        Check(SpinWait.SpinUntil(() => Scalar(connection, """
            SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()
              AND application_name = 'percentile-check' AND wait_event_type = 'Lock'
            """) == 1, TimeSpan.FromSeconds(3)), "Expected one blocked refresh");
        Check(Scalar(connection, """
            SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()
              AND application_name = 'percentile-check' AND state = 'idle'
            """) == 1, "Refresh consumed the only gameplay connection");
        Check(Scalar(connection, """
            SELECT count(*) FROM pg_locks l JOIN pg_stat_activity a USING(pid)
            WHERE a.datname = current_database() AND application_name = 'percentile-check'
              AND relation IN ('mag.characters'::regclass, 'mag.career_totals'::regclass)
              AND mode <> 'AccessShareLock'
            """) == 0, "Refresh requested a writer lock");
        Check(store.ReadForAccount("bravo").Count == 1 &&
            store.ApplyRewardForAccount("bravo", 2, "xp", "fresh", "enemy_killed", 1).Result == MagNetResult.Success,
            "Stalled refresh blocked gameplay");

        // Even an unrelated save queues behind a migration waiting for the
        // refresh's ACCESS SHARE. Keep totals blocked until the save finishes.
        var migration = Task.Run(() => Sql(connection, "ALTER TABLE mag.characters ADD COLUMN synthetic int"));
        Check(SpinWait.SpinUntil(() => Scalar(connection, """
            SELECT count(*) FROM pg_locks WHERE database = (SELECT oid FROM pg_database WHERE datname = current_database())
              AND relation = 'mag.characters'::regclass AND mode = 'AccessExclusiveLock' AND NOT granted
            """) == 1, TimeSpan.FromSeconds(2)), "ALTER did not queue behind the refresh");
        var timer = Stopwatch.StartNew();
        Check(store.SaveNominationsForAccount("alpha", 1, 2).Result == MagNetResult.Success &&
            timer.Elapsed < TimeSpan.FromMilliseconds(2200), "Refresh starved a save behind ALTER");
        migration.WaitAsync(TimeSpan.FromSeconds(1)).GetAwaiter().GetResult();
        Console.WriteLine($"Save behind queued ALTER completed in {timer.ElapsedMilliseconds} ms");
        page.ExpectFailure("PostgresException");
        tx.Rollback();
        page.CheckFallback();
        using var fresh = new PercentilePage(store);
        fresh.Ready(2);
        Check(fresh.Read()["stat14"] == 99, "XP-only character with no totals");
    }));

    public static void PercentileRecovery() => WithPostgres("percentile recovery", (database, connection) =>
    {
        var store = LocalCharacterStore.ForPostgres(database);
        store.CareerStatisticsEnabled = true;
        foreach (string name in new[] { "Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot" })
            Create(store, name.ToLowerInvariant(), name);
        Sql(connection, """
            INSERT INTO mag.career_totals(character_id,totals) VALUES
              (1,'{"modes":{"0":{"14":4,"89":1}}}'), (2,'{"modes":{"1":{"89":1}}}'),
              (3,'{"modes":null}'), (4,'{"weapons":{"5":"bad"}}'),
              (5,'{"modes":{"1":{"14":9223372036854775807},"2":{"14":1}}}'),
              (6,jsonb_build_object('junk',repeat('x',524288)));
            ALTER TABLE mag.career_totals RENAME TO samples;
            CREATE FUNCTION mag.stall() RETURNS jsonb LANGUAGE plpgsql AS
              'BEGIN PERFORM pg_sleep(5); RETURN NULL; END';
            CREATE VIEW mag.career_totals AS SELECT character_id,
              CASE WHEN character_id=2 THEN mag.stall() ELSE totals END AS totals FROM mag.samples;
            """);
        var clock = new RefreshClock();
        using var page = new PercentilePage(store, clock);
        void WaitFor(string message, int count = 1) =>
            Check(SpinWait.SpinUntil(() => page.Logged(message) == count, TimeSpan.FromSeconds(4)), message);
        Check(page.Read()["stat14"] == 0, "Pending refresh");
        WaitFor("reason=pending");
        WaitFor("reason=PostgresException fallback=0");
        Check(page.Read()["stat14"] == 0 && page.Logged("reason=pending") == 1, "Pending masked failure");

        Sql(connection, "DROP VIEW mag.career_totals; ALTER TABLE mag.samples RENAME TO career_totals");
        clock.Advance(15);
        WaitFor("ready characters=2");
        WaitFor("percentiles skipped rows=4");
        Check(page.Read()["stat14"] == 99, "Damaged peer disabled healthy rankings");
        clock.Advance(600);
        WaitFor("ready characters=2", 2);
        Check(page.Logged("percentiles skipped") == 1, "Repeated skip count");

        Sql(connection, "ALTER TABLE mag.career_totals RENAME TO samples");
        clock.Advance(600);
        WaitFor("reason=PostgresException fallback=last-good");
        clock.Advance(15);
        clock.Advance(30);
        clock.Advance(60);
        // Still serve the snapshot just before its one-hour expiry.
        clock.Advance(120, extra: 3599 - (600 + 15 + 30 + 60 + 120));
        Sql(connection, "ALTER TABLE mag.samples RENAME TO career_totals");
        Check(page.Read()["stat14"] == 99 && page.Logged("fallback=last-good") == 1, "Lost last good snapshot");
        Sql(connection, "ALTER TABLE mag.career_totals RENAME TO samples");
        clock.Advance(120);
        WaitFor("reason=PostgresException fallback=0", 2);
        Sql(connection, "ALTER TABLE mag.samples RENAME TO career_totals; DELETE FROM mag.career_totals WHERE character_id>2");
        Check(page.Read()["stat14"] == 0, "Expired snapshot");
        clock.Advance(120);
        WaitFor("ready characters=2", 3);
        WaitFor("percentiles skipped rows=0");
        Check(page.Read()["stat14"] == 99, "Did not recover");
        clock.Advance(600);
        WaitFor("ready characters=2", 4);
    });

    public static void PercentileCapacity() => WithPostgres("percentile capacity", (database, connection) =>
    {
        var store = LocalCharacterStore.ForPostgres(database);
        store.CareerStatisticsEnabled = true;
        Create(store, "alpha", "Alpha");
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [14] = 4, [89] = 1 }));
        // 90 character counters, the derived ratio and 113 weapon triples plus accuracy.
        Sql(connection, """
            INSERT INTO mag.characters(id,account,name,faction,head_id,voice_id,universe_id,np_id,experience)
              SELECT i,'user'||i,'User'||i,0,0,0,26,decode(repeat('00',36),'hex'),i FROM generate_series(2,12000) i;
            INSERT INTO mag.career_totals(character_id,totals)
              SELECT i, jsonb_build_object('modes',jsonb_build_object('1',
                (SELECT jsonb_object_agg(k,1) FROM generate_series(2,92) k WHERE k NOT IN (3,32))),
                'weapons',(SELECT jsonb_object_agg(k,'[1,2,1]'::jsonb) FROM generate_series(0,112) k))
              FROM generate_series(2,12000) i;
            """);
        using var page = new PercentilePage(store);
        page.ExpectFailure("capacity");
        page.CheckFallback();
    });

    public static void PercentileScale() => WithPostgres("percentile scale", (database, connection) =>
    {
        var store = LocalCharacterStore.ForPostgres(database);
        store.CareerStatisticsEnabled = true;
        Create(store, "alpha", "Alpha");
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [14] = 50001, [89] = 1 }));
        Sql(connection, """
            INSERT INTO mag.characters(id,account,name,faction,head_id,voice_id,universe_id,np_id,experience)
              SELECT i,'user'||i,'User'||i,0,0,0,26,decode(repeat('00',36),'hex'),i FROM generate_series(2,100001) i;
            UPDATE mag.characters SET deleted_at=now() WHERE id=100001;
            INSERT INTO mag.career_totals(character_id,totals)
              SELECT i,jsonb_build_object('modes',jsonb_build_object('1',jsonb_build_object('14',i)),
                  'weapons','{"5":[1,2,1]}'::jsonb) FROM generate_series(2,100001) i;
            """);
        var timer = Stopwatch.StartNew();
        using var page = new PercentilePage(store);
        page.Ready(100000);
        long refresh = timer.ElapsedMilliseconds;
        timer.Restart();
        for (int i = 0; i < 10; i++)
        {
            var ranks = page.Read();
            Check(ranks["stat14"] == 49 && ranks["stat32"] == 49 && page.Read(7)["item5.3"] == 0, "100k strict percentile");
        }
        Console.WriteLine($"Percentiles 100000 characters, startup and refresh {refresh} ms, 20 pages {timer.ElapsedMilliseconds} ms");
    });
}
