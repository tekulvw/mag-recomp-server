using Npgsql;
using RT.Models.MAG;
using Server.Medius;
using System.Buffers.Binary;
using System.Net;
using System.Net.Sockets;
using System.Text;

internal static partial class LeadershipProgressionChecks
{
    const string AwardQuery = "accountID=1&gameMode=0&blobType=1";

    static LocalCharacterStore AwardStore(string directory, string file = "characters.json") =>
        new(Path.Combine(directory, file), new PlainFileCommitter()) { ProgressionCatalog = AwardCatalog(directory) };

    static LocalCharacterStore EarnAwards(string directory)
    {
        var store = AwardStore(directory);
        Create(store, "alpha", "Alpha");
        var awards = new GameplayAwards212 { Xp = 10, Cash = 155, Ribbons = new[] { 33, 2 },
            Medals = new[] { 65 }, Progress = new() { [130] = 2, [14] = 5 } };
        Check(store.ApplyRewardForAccount("alpha", 1, "first", "one", "match_minor_victory", 1,
            awards: awards).ExperienceAwarded == 10, "synthetic awards");
        return store;
    }

    public static void AwardCash() => WithDirectory(directory =>
    {
        var store = EarnAwards(directory);
        store.EverythingOwned212 = true;
        uint Balance() => store.ReadCharacter("alpha", 1).ToRecord().Patch212Unknown32[1];
        Check(Balance() == 10_000_155, "earned cash hidden by everything-owned");
        string path = StorePath(store);
        var document = System.Text.Json.Nodes.JsonNode.Parse(File.ReadAllText(path));
        document["characters"][0]["awards212"]["cash"] = uint.MaxValue - 1;
        File.WriteAllText(path, document.ToJsonString());
        Check(Balance() == uint.MaxValue, "cash wrapped");
        store.EverythingOwned212 = false;
        Check(Balance() == uint.MaxValue - 1, "override changed the stored balance");
    });

    public static void AwardListenerRestart() => WithDirectory(directory =>
    {
        var blob = EarnAwards(directory).ReadCharacter("alpha", 1).Awards212.Blob();
        using var probe = new TcpListener(IPAddress.Loopback, 0);
        probe.Start();
        var port = (ushort)((IPEndPoint)probe.LocalEndpoint).Port;
        probe.Stop();
        string url = $"http://127.0.0.1:{port}{MagAwardService212.Path}?{AwardQuery}";
        using var client = new HttpClient(new HttpClientHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(2) };
        void Read() => Check(client.GetByteArrayAsync(url).GetAwaiter().GetResult().SequenceEqual(blob), "lobby blob");
        using (MagAwardService212.Listen(port, AwardStore(directory), _ => { })) Read();
        using var timedOut = new ManualResetEventSlim();
        using var restarted = MagAwardService212.Listen(port, AwardStore(directory), line =>
        {
            if (line.Contains("query failed")) timedOut.Set();
        });
        using var stalled = new TcpClient();
        stalled.Connect(IPAddress.Loopback, port);
        var stream = stalled.GetStream();
        stream.Write(Encoding.ASCII.GetBytes($"POST {MagAwardService212.Path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 100\r\n\r\nx"));
        Read();
        Check(timedOut.Wait(TimeSpan.FromSeconds(7)), "stalled body never timed out");
        Read();
    });

    public static void RefusedAward() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            settings.MagProtocolVersion = 1793;
            var store = AwardStore(directory);
            Create(store, "alpha", "Alpha");
            Create(store, "bravo", "Bravo");
            WithAdmission(store, async (host, bridge, _) =>
            {
                var alpha = await JoinFor(host, bridge, store, "alpha");
                var bravo = await JoinFor(host, bridge, store, "bravo");
                var outbox = new RewardOutbox();
                const string fields = ",\"awards\":{\"ribbons\":[4],\"medals\":[],\"xp\":5,\"cash\":55,\"progress\":{}}";
                outbox.Add(alpha, "alpha", 2, "wrong-owner", "match_minor_victory", fields);
                outbox.Add(bravo, "bravo", 2, "good", "match_minor_victory", fields);
                var reply = outbox.Answer(new() { ["op"] = "hello" }, RewardReply("enemy_killed", ""));
                Check(Parse(reply, out var parsed), "mixed award response");
                await InvokeHost(host, "SettleRewardsAsync", parsed).WaitAsync(AdmissionTimeout);
                Check(CommittedIds(bridge).SequenceEqual(new[] { "good" }) && store.ReadCharacter("alpha", 1).Awards212 == null &&
                    store.ReadCharacter("bravo", 2).Awards212.Cash == 55, "refused award held another character");
            }, "v212_awards_v1").GetAwaiter().GetResult();
        }
        finally { settings.MagProtocolVersion = previous; }
    });

    public static void LateAwardAfterOutage() => WithDirectory(directory => WithPostgres("1793 late award", (database, connection) =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            settings.MagProtocolVersion = 1793;
            var config = new NpgsqlConnectionStringBuilder(connection) { Pooling = false };
            using var isolated = new PostgresCharacterDatabase(config.ConnectionString);
            var store = LocalCharacterStore.ForPostgres(isolated);
            store.ProgressionCatalog = AwardCatalog(directory);
            Create(store, "alpha", "Alpha");
            WithAdmission(store, async (host, bridge, _) =>
            {
                var alpha = await JoinFor(host, bridge, store, "alpha");
                var outbox = new RewardOutbox();
                const string fields = ",\"awards\":{\"ribbons\":[4],\"medals\":[6],\"xp\":5,\"cash\":55,\"progress\":{}}";
                outbox.Add(alpha, "alpha", 1, "late", "match_minor_victory", fields);
                var reply = outbox.Answer(new() { ["op"] = "hello" }, RewardReply("enemy_killed", ""));
                Check(Parse(reply, out var parsed), "late award response");
                Task Offer() => InvokeHost(host, "SettleRewardsAsync", parsed).WaitAsync(AdmissionTimeout);

                // Use the test administrator connection to isolate only WithPostgres's throwaway database.
                void AllowConnections(bool allow) => Sql(Environment.GetEnvironmentVariable("MAG_TEST_POSTGRES"),
                    $"ALTER DATABASE {config.Database} ALLOW_CONNECTIONS {allow}");
                AllowConnections(false);
                try
                {
                    await Offer();
                    await Task.Delay(TimeSpan.FromSeconds(13));
                    await Offer();
                    Check(CommittedIds(bridge).Length == 0, "worker received an ACK during the outage");
                }
                finally { AllowConnections(true); }
                await Task.Delay(PostgresCharacterDatabase.UnavailableBackoff + TimeSpan.FromMilliseconds(100));
                await Offer();
                await Offer(); // Worker missed the first ACK.
                Check(CommittedIds(bridge).SequenceEqual(new[] { "late", "late" }), "late receipt not replayed");
            }, "v212_awards_v1").GetAwaiter().GetResult();

            var reopened = LocalCharacterStore.ForPostgres(database);
            reopened.ProgressionCatalog = store.ProgressionCatalog;
            WithAdmission(reopened, async (host, bridge, session) =>
            {
                var records = new List<MagCharacterRecord>();
                var request = new MagRetailJoinGameRequest { Preference = 1, Value = (uint)settings.MagGameType };
                Check((await host.JoinAsync(session, request, records.Add).WaitAsync(AdmissionTimeout)).Result == 0, "next admission");
                var record = records.Single();
                Check(record.Experience == 5 && record.Patch212Unknown32[1] == 55, "missing or repeated late payment");
                var blob = MagAwardService212.Lookup(reopened, AwardQuery);
                Check(BinaryPrimitives.ReadUInt32BigEndian(blob.AsSpan(3 + 4 * 4)) == 1 &&
                    BinaryPrimitives.ReadUInt32BigEndian(blob.AsSpan(1027)) == 1 << 6, "late ribbon or medal missing or repeated");
            }, "v212_awards_v1").GetAwaiter().GetResult();
        }
        finally { settings.MagProtocolVersion = previous; }
    }));

    public static void AwardDigest() => WithDirectory(directory =>
    {
        var store = AwardStore(directory);
        Create(store, "alpha", "Alpha");
        Create(store, "alpha", "Bravo");
        string path = StorePath(store);
        var document = System.Text.Json.Nodes.JsonNode.Parse(File.ReadAllText(path));
        var row = document["characters"][1].AsObject();
        row["awards212"] = System.Text.Json.Nodes.JsonNode.Parse("""{"ribbons":{"33":1,"2":3},"progress":{"130":2,"14":5}}""");
        File.WriteAllText(path, document.ToJsonString());
        var before = store.Summarize();
        row.Remove("experience");
        row.Remove("level");
        row["awards212"] = System.Text.Json.Nodes.JsonNode.Parse("""{"progress":{"14":5,"130":2},"ribbons":{"2":3,"33":1}}""");
        File.WriteAllText(path, document.ToJsonString());
        Check(before == store.Summarize() && store.ReadCharacter("alpha", 2).Experience == null,
            "default XP or key order changed the award digest or the saved row");
    });

    public static void AwardTransfer() => WithDirectory(directory => WithPostgres("1793 ribbon transfer", (database, connection) =>
    {
        var source = EarnAwards(directory);
        var pg = LocalCharacterStore.ForPostgres(database);
        pg.ProgressionCatalog = source.ProgressionCatalog;
        var before = source.Summarize();
        Check(pg.ImportFrom(source).After == before, "award import digest changed");
        var exported = AwardStore(directory, "exported.json");
        Check(pg.ExportTo(exported, false).Exported == before, "award export digest changed");
        var change = exported.RaiseLevelForAdmin("alpha", 3, true, Path.Combine(directory, "backups"));
        Check(change.Applied && AwardStore(directory, change.BackupPath).Summarize() == before, "award backup");
        Create(pg, "bravo", "Bravo");
        const string bravo = "accountID=2&gameMode=0&blobType=1";
        Check(MagAwardService212.Lookup(pg, bravo).SequenceEqual(new StoredAwards212().Blob()) &&
            MagAwardService212.Lookup(pg, "accountID=3&gameMode=0&blobType=1") == null, "empty awards vs missing character");
        Sql(connection, "UPDATE mag.characters SET awards_212 = '{\"cash\":-1}' WHERE id=2");
        Check(MagAwardService212.Lookup(pg, AwardQuery).SequenceEqual(source.ReadCharacter("alpha", 1).Awards212.Blob()),
            "unrelated broken character prevents public lookup");
    }));

    public static void AwardUpgrade() => WithPostgres("1793 ribbon migrations", (database, connection) =>
    {
        // Look only at the ledger the shipped schema-four startup reads.
        void LegacyStartup()
        {
            Check(Scalar(connection, "SELECT max(version) FROM mag.schema_migrations") == 4 &&
                Scalar(connection, "SELECT count(*) FROM mag.schema_migrations") == 4, "schema-four startup refused");
            Check(Scalar(connection, "SELECT count(*) FROM mag.additive_migrations WHERE version IN (5,6)") == 2,
                "missing additive migration");
        }

        bool combined = typeof(PostgresCharacterDatabase).Assembly.GetManifestResourceNames()
            .Any(name => name.StartsWith("MagCharacterStore.Migrations.0005_"));
        void StatisticsOnly()
        {
            if (combined) Check(database.Migrate(5) == 1, "apply statistics");
            else Sql(connection, "CREATE TABLE mag.synthetic_statistics (character_id bigint PRIMARY KEY); " +
                "INSERT INTO mag.additive_migrations(version,name,sha256) VALUES (5,'0005_synthetic.sql','synthetic')");
        }
        foreach (bool statsFirst in new[] { true, false })
        {
            Sql(connection, "DROP SCHEMA mag CASCADE");
            Check(database.Migrate(4) == 4, "install legacy store");
            if (statsFirst) StatisticsOnly();
            if (!statsFirst && combined)
            {
                // Model the standalone awards build by applying only its embedded SQL.
                var assembly = typeof(PostgresCharacterDatabase).Assembly;
                const string name = "0006_awards_212.sql";
                using var stream = assembly.GetManifestResourceStream("MagCharacterStore.Migrations." + name);
                using var bytes = new MemoryStream();
                stream.CopyTo(bytes);
                string hash = Convert.ToHexStringLower(System.Security.Cryptography.SHA256.HashData(bytes.ToArray()));
                Sql(connection, Encoding.UTF8.GetString(bytes.ToArray()) +
                    $"INSERT INTO mag.additive_migrations(version,name,sha256) VALUES (6,'{name}','{hash}')");
            }
            else Check(database.Migrate() == 1, "apply awards");
            if (!statsFirst) StatisticsOnly();
            LegacyStartup();
            database.RequireCurrentSchema();
            Check(database.Migrate() == 0, "reapplied additive migration");
        }
        Sql(connection, "WITH moved AS (DELETE FROM mag.additive_migrations WHERE version=6 RETURNING *) " +
            "INSERT INTO mag.schema_migrations SELECT * FROM moved");
        Check(database.Migrate() == 0, "pre-review migration ran twice");
        LegacyStartup();
        Sql(connection, "UPDATE mag.additive_migrations SET sha256='altered' WHERE version=6");
        try { database.RequireCurrentSchema(); throw new Exception("altered award migration accepted"); }
        catch (InvalidDataException error) { Check(error.Message.Contains("migration 6"), "wrong migration refused"); }
    });
}
