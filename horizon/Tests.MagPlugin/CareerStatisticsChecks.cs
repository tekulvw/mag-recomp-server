using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Xml.Linq;
using Server.Medius;
using RT.Models.MAG;

internal static class CareerStatisticsChecks
{
    public static void Bridge()
    {
        bool Parse(string kind, string sheet) {
            var line = System.Text.Encoding.ASCII.GetBytes($$"""
            {"v":2,"request_id":"synthetic-request","ok":true,"error":null,"messages":[],"rewards":[
             {"reward_id":"stat1","match_id":"synthetic-match-id","reservation_id":"synthetic-player-id","world_id":1,
              "player_id":1,"character_id":1,"account_id":"synthetic","kind":"{{kind}}","units":1,"statistics":{{sheet}}}
            ]}
            """);
            return GameplayBridgeResponseCodec.TryParse(line, "synthetic-request", true, out var reply) &&
                reply.Rewards.Single().Statistics?.Values[14] == 3;
        }
        const string good = """{"mode":1,"values":{"14":3,"137":2}}""";
        const string weapon = """{"mode":1,"values":{"14":3},"weapons":{"42":[3,9,5]}}""";
        if (!Parse("career_statistics", weapon) || Parse("career_statistics", weapon.Replace("3,9,5","3,-1,5")) ||
            !Parse("career_statistics", good) || Parse("enemy_killed", good) ||
            Parse("career_statistics", good.Replace("137", "14")) || Parse("career_statistics", good.Replace("137", "138")) ||
            Parse("career_statistics", good.Replace(":3", ":-1"))) throw new Exception("career envelope");
    }

    public static void Download() => DownloadAsync().GetAwaiter().GetResult();

    // The distribution has no game inputs. Bind a temporary loopback listener
    // with synthetic labels instead of loading an operator's pinned map.
    static async Task DownloadAsync()
    {
        string path = Path.Combine(Path.GetTempPath(), $"synthetic-career-http-{Guid.NewGuid()}.json");
        var previous = Server.Medius.Program.MagLoginTickets;
        try
        {
            var store = new LocalCharacterStore(path, new Character212Checks.SyntheticCommitter()) { CareerStatisticsEnabled = true };
            store.CreateForAccount(new MagCreateCharacterRequest {
                AccountName = "Example", Faction = 0, UniverseId = 26, NpId = new byte[36]
            }, "synthetic");
            store.ApplyStatistics("synthetic", 1, "round-one", new(4, new() { [14] = 4, [16] = 2, [19] = 3 }));
            var registry = Server.Medius.Program.MagLoginTickets = new MagLoginRegistry();
            var lease = registry.IssueForAccount("synthetic", 1, 1, DateTime.UtcNow);
            if (!registry.TryBind(lease.AccessToken, lease.SessionKey, lease.ApplicationId, 1, "synthetic-channel", DateTime.UtcNow, out _))
                throw new Exception("Synthetic MLS lease");
            using var temp = new TcpListener(IPAddress.Loopback, 0);
            temp.Start();
            ushort port = checked((ushort)((IPEndPoint)temp.LocalEndpoint).Port);
            temp.Stop();
            const BindingFlags flags = BindingFlags.Instance | BindingFlags.NonPublic;
            var type = typeof(MagCareerEndpoint);
            var endpoint = Activator.CreateInstance(type, flags, null, new object[] {
                port, store, """{"14":"SyntheticKills","16":"SyntheticDeaths"}"""u8.ToArray(), (Action<string>)(_ => {})
            }, null)!;
            using var listener = (HttpListener)type.GetField("_listener", flags)!.GetValue(endpoint)!;
            listener.Start();
            Task serving = (Task)type.GetMethod("Serve", flags)!.Invoke(endpoint, null)!;
            using var http = new HttpClient(new HttpClientHandler { UseProxy = false, AllowAutoRedirect = false }) {
                BaseAddress = new Uri($"http://127.0.0.1:{port}/"), Timeout = TimeSpan.FromSeconds(10)
            };
            const string login = "account/SP_Login_Submit_MAG.do";
            const string stats = "stats/Stats_CareerStatsByID.do";
            async Task Status(string url, HttpStatusCode expected)
            {
                using var response = await http.GetAsync(url);
                if (response.StatusCode != expected) throw new Exception($"Unexpected career response {response.StatusCode}");
            }
            await Status(login + "?applicationID=20231&MediusAccountID=2", HttpStatusCode.Forbidden);
            using var form = new FormUrlEncodedContent(new Dictionary<string, string> { ["applicationID"] = "20231", ["MediusAccountID"] = "1" });
            using var accepted = await http.PostAsync(login, form);
            var root = XElement.Parse(await accepted.Content.ReadAsStringAsync());
            if (root.Element("account")?.Element("accountID")?.Value != "1") throw new Exception("Career login");
            foreach (int family in new[] { 0, 1 })
            {
                var xml = await http.GetStringAsync(stats + $"?PlayerID=1&gameMode={family}");
                var rows = XElement.Parse(xml).Element("stats")!.Elements("stat").ToDictionary(e => e.Attribute("name")!.Value, e => e.Value);
                if (rows.Count != 2 || rows["SyntheticKills"] != "4" || rows["SyntheticDeaths"] != "2")
                    throw new Exception("Career download");
            }
            await Status(stats + "?PlayerID=1&gameMode=2", HttpStatusCode.BadRequest);
            await Status(stats + "?PlayerID=1&PlayerID=2&gameMode=0", HttpStatusCode.BadRequest);
            await Status(stats + "?PlayerID=3&gameMode=0", HttpStatusCode.NotFound);
            await Status("account/Account_Logout.do", HttpStatusCode.OK);
            listener.Stop();
            await serving.WaitAsync(TimeSpan.FromSeconds(5));
        }
        finally
        {
            Server.Medius.Program.MagLoginTickets = previous;
            File.Delete(path);
        }
    }

    public static void JsonBound()
    {
        string path = Path.Combine(Path.GetTempPath(), $"synthetic-career-bound-{Guid.NewGuid()}.json");
        try
        {
            long time = 1000;
            var store = new LocalCharacterStore(path, new Character212Checks.SyntheticCommitter()) {
                CareerStatisticsEnabled = true, Clock = () => DateTimeOffset.FromUnixTimeSeconds(time)
            };
            store.CreateForAccount(new MagCreateCharacterRequest {
                AccountName = "Example", Faction = 0, UniverseId = 26, NpId = new byte[36]
            }, "synthetic");
            var weapons = new SortedDictionary<ushort, int[]>();
            for (ushort i = 0; i < 100; i++) weapons.Add(i, new[] { 1, 20, 4 });
            var sheet = new GameplayStatistics(2, new() { [14] = 100, [19] = 4, [89] = 1 }, weapons);
            for (int i = 0; i < 160; i++)
            {
                if (store.ApplyStatistics("synthetic", 1, $"match-{i}", sheet, ++time).Result != MagNetResult.Success)
                    throw new Exception("Stats-only match refused");
            }
            if (store.ApplyStatistics("synthetic", 1, "match-0", sheet, 1001).Reason != "statistics-match-pruned" ||
                !store.ApplyStatistics("synthetic", 1, "match-159", sheet, time).Duplicate)
                throw new Exception("Statistics compaction lost replay protection");
            var c = store.ReadCharacter("synthetic", 1);
            if (c.CareerStatistics[14] != 16000 || c.CareerStatistics[19] != 4 || c.Career.Weapons[2][1] != 3200 ||
                new FileInfo(path).Length >= LocalCharacterStore.MaximumStoreBytes)
                throw new Exception("Statistics compaction lost totals");
        }
        finally { File.Delete(path); }
    }

    public static void Run()
    {
        string path = Path.Combine(Path.GetTempPath(), $"synthetic-stats-{Guid.NewGuid()}.json");
        try
        {
            LocalCharacterStore Open() => new(path, new Character212Checks.SyntheticCommitter()) { CareerStatisticsEnabled = true };
            var store = Open();
            if (store.CreateForAccount(new MagCreateCharacterRequest {
                AccountName = "Example", Faction = 0, UniverseId = 26, NpId = new byte[36]
            }, "synthetic").Result != MagNetResult.Success) throw new Exception("create");
            GameplayStatistics Sheet(int kills, int best) => new(0, new() { [14] = kills, [19] = best, [89] = 1, [94] = 1 });
            void Apply(string key, GameplayStatistics sheet, bool duplicate = false)
            {
                var outcome = Open().ApplyStatistics("synthetic", 1, key, sheet);
                if (outcome.Result != MagNetResult.Success || outcome.Duplicate != duplicate || outcome.ExperienceAwarded != 0)
                    throw new Exception("snapshot replay");
            }
            Apply("round-one", Sheet(4, 2));
            Apply("round-one", Sheet(4, 2), true);
            Apply("round-one", Sheet(2, 1), true);
            Apply("round-one", Sheet(5, 3));
            Apply("round-two", Sheet(2, 1));
            if (File.ReadAllText(path).Contains("careerMatches")) throw new Exception("unbounded per-character history");
            var c = Open().ReadCharacter("synthetic", 1);
            if (c.CareerStatistics[14] != 7 || c.CareerStatistics[19] != 3 || c.CareerStatistics[89] != 2 ||
                c.CareerByMode["0/0"][94] != 2) throw new Exception("career totals");
            var xml = MagCareerEndpoint.Render(c, new Dictionary<byte, string> { [14] = "A & B", [19] = "MAX", [16] = "ABSENT" });
            var stats = System.Xml.Linq.XElement.Parse(xml).Elements().Single().Elements("stat").ToArray();
            if (stats.Length != 3 || stats[2].Value != "0" || stats[0].Value != "7" || stats[0].Attribute("name")?.Value != "A & B" ||
                stats[1].Value != "3" || xml.Contains("synthetic")) throw new Exception("SVO XML");
            if (store.ApplyStatistics("other", 1, "test", Sheet(1,1)).Result == MagNetResult.Success ||
                store.ApplyStatistics("synthetic", 1, "test", Sheet(-1,1)).Result == MagNetResult.Success ||
                new LocalCharacterStore(path).ApplyStatistics("synthetic", 1, "test", Sheet(1,1)).Result == MagNetResult.Success)
                throw new Exception("invalid career update");
        }
        finally { File.Delete(path); }
    }
}

internal static partial class LeadershipProgressionChecks
{
    // Exercise the actual host's admission owner and ACK path after an early
    // release. Reuse the synthetic MLS and worker loopback pair.
    public static void CareerAfterRelease() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            foreach (var (protocol, supports) in new[] { (1793u,false), (1793u,true), (1740u,true) })
            {
                settings.MagProtocolVersion = protocol;
                var store = new LocalCharacterStore(Path.Combine(directory, $"stats-{protocol}-{supports}.json"), new PlainFileCommitter())
                    { ProgressionCatalog = Load(directory, Catalog()), CareerStatisticsEnabled = true };
                Create(store, "alpha", "Alpha");
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Synthetic statistics admission");
                    var admitted = bridge.Latest("reserve");
                    Check(admitted["character"]!["career_statistics"]?.GetValue<bool>() ==
                        (protocol == 1793 && supports ? true : (bool?)null), "Wrong statistics opt-in");
                    await Release(host, admitted).WaitAsync(AdmissionTimeout);
                    var response = RewardReply("career_statistics", ""","statistics":{"mode":2,"values":{"14":4,"71":3}}""");
                    var reward = response["rewards"]![0]!;
                    foreach (string key in new[] { "reservation_id", "world_id", "player_id" })
                        reward[key] = admitted[key]!.DeepClone();
                    Check(Parse(response, out var receipt), "Synthetic statistics receipt");
                    for (int attempt = 0; attempt < 2; attempt++)
                    {
                        await InvokeHost(host, "SettleRewardsAsync", receipt).WaitAsync(AdmissionTimeout);
                        await ((Task)typeof(LocalDmeHost).GetField("_careerWorker", HostInternals)!.GetValue(host)!).WaitAsync(AdmissionTimeout);
                    }
                    var stored = store.ReadCharacter("alpha", 1);
                    if (protocol == 1793 && supports)
                    {
                        Check(stored.CareerStatistics?[14] == 4 && stored.CareerByMode.Count == 1 &&
                            (stored.Experience ?? 0) == 0, "Lost or repeated late receipt");
                        Check(bridge.Latest("progression_committed")["reward_id"]!.GetValue<string>() == "test-reward",
                            "No career acknowledgement");
                    }
                    else Check(stored.CareerStatistics == null && !bridge.Requests.Any(r =>
                        r["op"]!.GetValue<string>() == "progression_committed"), "Legacy statistics receipt committed");
                }, supports ? new[] { "career_statistics_v1" } : Array.Empty<string>()).GetAwaiter().GetResult();
            }
        }
        finally { settings.MagProtocolVersion = previous; }
    });
}
