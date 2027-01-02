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
    // Exercise the real listener with synthetic labels, including the full
    // number of fields on a retail page.
    sealed class PercentilePage : IDisposable
    {
        readonly MagCareerEndpoint _endpoint;
        readonly HttpClient _http = new(new HttpClientHandler { UseProxy = false, UseCookies = false });
        readonly ConcurrentQueue<string> _logs = new();
        readonly TaskCompletionSource<string> _refresh = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public PercentilePage(LocalCharacterStore store)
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
                if (line.StartsWith("MAG career percentiles ")) _refresh.TrySetResult(line);
            });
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
            string status = _refresh.Task.WaitAsync(TimeSpan.FromSeconds(5)).GetAwaiter().GetResult();
            Check(status.EndsWith($"unavailable reason={reason} fallback=0"), status);
        }

        public void CheckFallback()
        {
            Check(Read()["stat14"] == 0 && Read()["stat14"] == 0 &&
                _logs.Count(l => l.Contains("percentiles unavailable")) == 1, "Fallback was not zero or repeated its warning");
        }

        public Dictionary<string, int> Read(int family = 0)
        {
            var bytes = _http.GetByteArrayAsync($"stats/Stats_CareerStatsByID.do?PlayerID=1&gameMode={family}").GetAwaiter().GetResult();
            Check(bytes.Length <= 65536, "Oversized career reply");
            var rows = XElement.Parse(System.Text.Encoding.UTF8.GetString(bytes)).Descendants("stat")
                .ToDictionary(e => (string)e.Attribute("name"), e => (int)e.Attribute("percentile"));
            Check(rows.Count == (family < 2 ? 134 : 452) && rows.Values.All(v => v is >= 0 and <= 100), "Invalid percentile page");
            return rows;
        }

        public void Dispose()
        {
            _http.Dispose();
            _endpoint.Dispose();
        }
    }

    public static void PercentileBoundaries() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "stats.json"), new Character212Checks.SyntheticCommitter())
            { CareerStatisticsEnabled = true };
        Create(store, "alpha", "Alpha");
        using var empty = new PercentilePage(store);
        empty.Ready(0);
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [89] = 1, [14] = 1, [16] = 4, [19] = 2 },
            new() { [5] = new[] { 1, 3, 1 } }));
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
        Check(ranks["stat14"] == 0 && ranks["stat16"] == 100 && ranks["stat19"] == 33 && ranks["stat89"] == 0 &&
            ranks["stat32"] == 0 && ranks["one"] == 0 && page.Read(2)["item5.3"] == 33, "Ties, floor or direction");
        // Fresh totals must never outrank the same player's stale sample.
        store.ApplyStatistics("alpha", 1, "another", new(4, new() { [14] = 2, [19] = 1, [28] = 1 },
            new() { [5] = new[] { 0, 7, 0 } }));
        ranks = page.Read();
        Check(ranks["stat14"] == 66 && ranks["stat19"] == 33 && ranks["stat28"] == 100 &&
            page.Read(3)["item5.3"] == 33, "Changed totals or stale self exclusion");
    });

    public static void PercentileIsolation() => WithPostgres("percentile isolation", (database, connection) => WithDirectory(directory =>
    {
        var store = LocalCharacterStore.ForPostgres(database);
        store.CareerStatisticsEnabled = true;
        Create(store, "alpha", "Alpha");
        Create(store, "bravo", "Bravo");
        store.ApplyStatistics("alpha", 1, "first", new(0, new() { [14] = 4, [89] = 1 }));
        store.ProgressionCatalog = Load(directory, Catalog());
        using var blocker = new NpgsqlConnection(connection);
        blocker.Open();
        using var tx = blocker.BeginTransaction();
        using (var hold = new NpgsqlCommand("LOCK TABLE mag.career_totals IN ACCESS EXCLUSIVE MODE", blocker, tx))
            hold.ExecuteNonQuery();
        var startup = Task.Run(() => new PercentilePage(store));
        using var page = startup.WaitAsync(TimeSpan.FromSeconds(3)).GetAwaiter().GetResult();
        Check(SpinWait.SpinUntil(() => Scalar(connection, """
            SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()
              AND wait_event_type = 'Lock' AND query LIKE '%LEFT JOIN mag.career_totals%'
            """) == 1, TimeSpan.FromSeconds(3)), "Expected one blocked refresh");
        var ordinary = Task.Run(() => store.ReadForAccount("bravo").Count == 1 &&
            store.ApplyRewardForAccount("bravo", 2, "xp", "fresh", "enemy_killed", 1).Result == MagNetResult.Success &&
            store.SaveNominationsForAccount("alpha", 1, 2).Result == MagNetResult.Success);
        Check(ordinary.Wait(TimeSpan.FromSeconds(3)) && ordinary.Result, "Stalled refresh blocked character operations");
        // Force a real query error without waiting for the production deadline.
        using var impatient = new PostgresCharacterDatabase(new NpgsqlConnectionStringBuilder(connection) {
            Options = "-c lock_timeout=300ms"
        }.ConnectionString);
        var shortStore = LocalCharacterStore.ForPostgres(impatient);
        shortStore.CareerStatisticsEnabled = true;
        using var timeout = new PercentilePage(shortStore);
        timeout.ExpectFailure("PostgresException");
        tx.Rollback();
        timeout.CheckFallback();
        page.Ready(2);
        Check(page.Read()["stat14"] == 100, "XP-only character with no totals");
        Sql(connection, """INSERT INTO mag.career_totals(character_id,totals) VALUES (2,'{"modes":null}')""");
        using var broken = new PercentilePage(store);
        broken.ExpectFailure("InvalidDataException");
        broken.CheckFallback();
        Check(page.Read()["stat14"] == 100, "Page re-scanned other characters");
    }));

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
            Check(page.Read()["stat14"] == 49 && page.Read(7)["item5.3"] == 0, "100k strict percentile");
        Console.WriteLine($"Percentiles 100000 characters, startup and refresh {refresh} ms, 20 pages {timer.ElapsedMilliseconds} ms");
    });
}
