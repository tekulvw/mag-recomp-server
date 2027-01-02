using Server.Medius;
using System.Buffers.Binary;

internal static partial class LeadershipProgressionChecks
{
    static MagProgressionCatalog AwardCatalog(string directory)
    {
        var fixture = LegacyCatalog();
        fixture["table"]!["Awards"]!["RibbonEarned"] = 5;
        fixture["table"]!["Awards"]!["MedalEarned"] = 0;
        return Load(directory, fixture);
    }

    public static void RibbonSettlement() => WithDirectory(directory =>
    {
        const string final = "match_minor_victory";
        const string fields = ",\"awards\":{\"ribbons\":[2,33],\"medals\":[65],\"xp\":10,\"cash\":150,\"progress\":{\"14\":4}}";
        Check(Parse(RewardReply(final, fields), out var reply), "award result rejected");
        Check(!Parse(RewardReply("enemy_killed", fields), out _), "award on ordinary action");
        Check(!Parse(RewardReply(final, fields + ",\"frago\":true"), out _), "award with FRAGO context");
        Check(!Parse(RewardReply(final, fields.Replace("2,33", "2,2")), out _), "duplicate ribbon");
        Check(!Parse(RewardReply(final, fields.Replace("65", "128")), out _), "invalid medal");
        Check(!Parse(RewardReply(final, fields.Replace("\"xp\":10", "\"xp\":11")), out _), "wrong XP accepted");
        var awards = reply.Rewards.Single().Awards;
        var path = Path.Combine(directory, "characters.json");
        var catalog = AwardCatalog(directory);
        LocalCharacterStore Open() => new(path, new PlainFileCommitter()) { ProgressionCatalog = catalog };
        Create(Open(), "alpha", "Alpha");
        var result = Open().ApplyRewardForAccount("alpha", 1, "first", "match", final, 1, awards: awards);
        Check(result.ExperienceAwarded == 10 && result.MatchExperience == 10 && result.ShouldNotifyCharacterRecord && !result.Duplicate, "first award");
        Check(Open().ApplyRewardForAccount("alpha", 1, "first", "match", final, 1, awards: awards).Duplicate, "replay lost");
        Check(Open().ApplyRewardForAccount("alpha", 1, "first", "match", final, 1).Reason == "reward-receipt-mismatch", "changed replay");
        var character = Open().ReadCharacter("alpha", 1);
        Check(character.Experience == 10 && character.ToRecord().Patch212Unknown32[1] == 150, "cash not saved");
        Check(character.Awards212.Progress[14] == 4 && character.Awards212.Ribbons[33] == 1, "award replayed");
        var blob = character.Awards212.Blob();
        const string query = "accountID=1&gameMode=0&blobType=1";
        Check(MagAwardService212.Lookup(Open(), query).SequenceEqual(blob), "service record");
        Check(MagAwardService212.Lookup(Open(), query + "&accountID=1") == null &&
            MagAwardService212.Lookup(Open(), "accountID=2&gameMode=0&blobType=1") == null &&
            MagAwardService212.Lookup(Open(), "accountID=1&gameMode=0&blobType=2") == null, "query isolation");
        using (var probe = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, 0))
        {
            probe.Start();
            var port = (ushort)((System.Net.IPEndPoint)probe.LocalEndpoint).Port;
            probe.Stop();
            using var listener = MagAwardService212.Listen(port, Open(), _ => { });
            using var client = new HttpClient(new HttpClientHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(5) };
            string url = $"http://127.0.0.1:{port}{MagAwardService212.Path}";
            Check(client.GetByteArrayAsync(url + "?" + query).GetAwaiter().GetResult().SequenceEqual(blob), "service GET");
            using var replyBody = client.PostAsync(url, new StringContent(query)).GetAwaiter().GetResult();
            Check(replyBody.IsSuccessStatusCode && replyBody.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult().SequenceEqual(blob), "service POST");
        }
        Check(blob.Length == 1059 && blob.AsSpan(0,3).SequenceEqual(new byte[] {144,1,1}), "blob header");
        Check(BinaryPrimitives.ReadUInt32BigEndian(blob.AsSpan(3 + 4 * 33)) == 1 &&
            BinaryPrimitives.ReadUInt32BigEndian(blob.AsSpan(1027 + 8)) == 2, "blob counts and bits");
        Check(Parse(RewardReply(final, fields.Replace("[65]", "[]")), out var next), "second award result");
        Open().ApplyRewardForAccount("alpha", 1, "second", "later", final, 1, awards: next.Rewards.Single().Awards);
        var summary = MagAdminOperations.Show(Open(), "alpha", directory, DateTime.UtcNow);
        var output = new StringWriter();
        Check(MagAdminCli.Run(new[] { "character", "show", "alpha" }, Open(), directory, directory,
            DateTime.UtcNow, output, TextWriter.Null) == 0 && output.ToString().Contains("#33 x2") &&
            output.ToString().Contains("#65"), "mag-admin award counts");
        Check(summary.Awards212.Cash == 300 && summary.Awards212.Ribbons[2] == 2 &&
            summary.Awards212.Medals.Count == 1, "admin totals");
    });
    public static void AwardAdmission() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            foreach (uint protocol in new uint[] {1740, 1793})
            {
                settings.MagProtocolVersion = protocol;
                var store = new LocalCharacterStore(Path.Combine(directory, $"test-{protocol}.json"), new PlainFileCommitter())
                    { ProgressionCatalog = AwardCatalog(directory) };
                Create(store, "alpha", "Alpha");
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "award admission");
                    var admission = bridge.Latest("reserve");
                    Check((admission["character"]!["award_career"] != null) == (protocol == 1793), "wrong career protocol");
                    var response = RewardReply("match_minor_victory",
                        ",\"awards\":{\"ribbons\":[4],\"medals\":[6],\"xp\":5,\"cash\":55,\"progress\":{\"14\":1}}");
                    foreach (string key in new[] { "reservation_id", "world_id", "player_id" })
                        response["rewards"]![0]![key] = admission[key]!.DeepClone();
                    Check(Parse(response, out var parsed), "award response");
                    await InvokeHost(host, "SettleRewardsAsync", parsed).WaitAsync(AdmissionTimeout);
                    Check((store.ReadCharacter("alpha", 1).Awards212?.Cash ?? 0) == (protocol == 1793 ? 55 : 0), "wrong stored protocol");
                }, "v212_awards_v1").GetAwaiter().GetResult();
                if (protocol == 1793)
                {
                    // New host and store, no in-memory reservation or receipt state.
                    var restarted = AwardStore(directory, $"test-{protocol}.json");
                    WithAdmission(restarted, async (host, bridge, session) =>
                    {
                        Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "lobby restart");
                        var career = bridge.Latest("reserve")["character"]["award_career"];
                        Check(career["totals"]["14"].GetValue<long>() == 1 && career["medals"][0].GetValue<int>() == 6,
                            "restart lost career counters or medal ownership");
                    }, "v212_awards_v1").GetAwaiter().GetResult();
                }
            }
        }
        finally { settings.MagProtocolVersion = previous; }
    });

    public static void AwardPostgres() => WithDirectory(directory => WithPostgres("1793 ribbon persistence", (database, _) =>
    {
        var catalog = AwardCatalog(directory);
        LocalCharacterStore Open()
        {
            var store = LocalCharacterStore.ForPostgres(database);
            store.ProgressionCatalog = catalog;
            return store;
        }
        Create(Open(), "alpha", "Alpha");
        var awards = new GameplayAwards212 { Xp = 5, Cash = 77, Ribbons = new[] { 3 }, Medals = new[] { 42 }, Progress = new() { [14] = 5 } };
        ProgressionRewardOutcome Commit() => Open().ApplyRewardForAccount("alpha", 1, "award", "round", "match_minor_victory", 1, awards: awards);
        Check(!Commit().Duplicate && Commit().Duplicate, "Postgres award idempotence");
        var stored = Open().ReadCharacter("alpha", 1).Awards212;
        Check(stored.Cash == 77 && stored.Ribbons[3] == 1 && stored.Medals.Contains(42) && stored.Progress[14] == 5, "Postgres award balances");
    }));
}
