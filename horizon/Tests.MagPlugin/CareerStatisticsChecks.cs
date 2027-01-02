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
        var settings = new Server.Medius.Config.ServerSettings();
        foreach (string value in new[] { "", "https://127.0.0.1:443/", "https://mag-stats.invalid:443/svo/" })
            settings.MagSvoUrl = value;
        foreach (string value in new[] { "https://mag-stats.invalid/svo/", "https://mag-stats.invalid:443/",
            "https://mag-stats.invalid:443/svo/other/", "https://mag-stats.invalid.example:443/svo/" })
        {
            try { settings.MagSvoUrl = value; throw new Exception("Unsafe URL accepted"); }
            catch (ArgumentException) { }
        }
        string path = Path.Combine(Path.GetTempPath(), $"synthetic-career-http-{Guid.NewGuid()}.json");
        try
        {
            var store = new LocalCharacterStore(path, new Character212Checks.SyntheticCommitter()) { CareerStatisticsEnabled = true };
            foreach (string owner in new[] { "synthetic", "other" })
                store.CreateForAccount(new MagCreateCharacterRequest {
                    AccountName = owner, Faction = 0, UniverseId = 26, NpId = new byte[36]
                }, owner);
            var sheet = new GameplayStatistics(4, new() { [14] = 4, [16] = 2, [19] = 3 }, new() { [5] = new[] { 2, 8, 4 } });
            store.ApplyStatistics("synthetic", 1, "round-one", sheet);
            store.ApplyStatistics("synthetic", 1, "round-one", sheet);
            using var signer = ECDsa.Create(ECCurve.NamedCurves.nistP256);
            long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            byte[] Ticket(long expires, string audience = "local-test") =>
                PortalTicketChecks.Sign(signer, PortalTicketChecks.Unsigned(2, now - 100, expires, 99,
                    new byte[16], audience, "Synthetic"));
            var verifier = new MagPortalTicketVerifier(new Dictionary<byte, byte[]> { [2] = signer.ExportSubjectPublicKeyInfo() }, "local-test");
            const string labels = """
                {"characters":{"14":"A","16":"B","28":"C"},"extras":["D"],
                "weapons":[{"item":5,"names":["One","Two","Three","Four"]}]}
                """;
            var logs = new System.Collections.Concurrent.ConcurrentQueue<string>();
            using var endpoint = new MagCareerEndpoint(IPAddress.Loopback, 0, store, System.Text.Encoding.UTF8.GetBytes(labels),
                verifier, logs.Enqueue, c => new byte[] { checked((byte)c.Id) });
            int port = endpoint.Start();
            using var stalled = new TcpClient();
            await stalled.ConnectAsync(IPAddress.Loopback, port);
            await stalled.GetStream().WriteAsync("POST /svo/account/SP_Login_Submit_MAG.do HTTP/1.0\r\nHost: proxy.invalid\r\nContent-Length: 128\r\n\r\nshort"u8.ToArray());
            using var http = new HttpClient(new HttpClientHandler { UseProxy = false, AllowAutoRedirect = false, UseCookies = false }) {
                BaseAddress = new Uri($"http://127.0.0.1:{port}/"), Timeout = TimeSpan.FromSeconds(3)
            };
            http.DefaultRequestHeaders.Host = "proxy.invalid";
            const string login = "svo/account/SP_Login_Submit_MAG.do";
            const string stats = "stats/Stats_CareerStatsByID.do";
            const string own = stats + "?PlayerID=1&gameMode=0";
            const string award = "svo/stats/Stats_BinaryStatsDownload_Submit.do?accountID=1&gameMode=0&blobType=1";
            async Task Missing(string url, byte[] body = null)
            {
                using var r = body == null ? await http.GetAsync(url) : await http.PostAsync(url, new ByteArrayContent(body));
                if (r.StatusCode != HttpStatusCode.NotFound) throw new Exception($"Unexpected response {r.StatusCode}");
            }
            async Task Unauthorized(string url)
            {
                using var r = await http.GetAsync(url);
                if (r.StatusCode != HttpStatusCode.Unauthorized) throw new Exception($"Expected client re-login signal, got {r.StatusCode}");
            }
            await Unauthorized(own);
            await Unauthorized(award);
            await Missing(login, Ticket(now - 1));
            await Missing(login, Ticket(now + 100, "elsewhere"));
            byte[] invalid = Ticket(now + 100);
            invalid[^1] ^= 1;
            await Missing(login, invalid);
            byte[] ticket = Ticket(now + 600);
            await Missing(login + "?accountID=1", ticket);
            async Task<string> SignIn()
            {
                using var response = await http.PostAsync(login, new ByteArrayContent(ticket));
                var root = XElement.Parse(await response.Content.ReadAsStringAsync());
                var account = root.Elements().Single();
                if (root.Name != "xml" || account.Element("accountID")?.Value != "99" ||
                    account.Element("status")?.Element("message")?.Value != "acct_login_success") throw new Exception("Login XML");
                string value = response.Headers.GetValues("Set-Cookie").Single();
                if (!value.Contains("HttpOnly") || !value.Contains("Secure") || !value.Contains("Expires=") ||
                    Convert.FromHexString(value.Split(';')[0].Split('=')[1]).Length != 32) throw new Exception("Session attributes");
                return value.Split(';')[0];
            }
            if (Environment.GetEnvironmentVariable("MAG_TEST_CAREER_CAPACITY") == "1")
            {
                async Task<string> Other(uint id)
                {
                    byte[] body = PortalTicketChecks.Sign(signer, PortalTicketChecks.Unsigned(2, now - 100, now + 600, id,
                        new byte[16], "local-test", $"Player{id}"));
                    using var response = await http.PostAsync(login, new ByteArrayContent(body));
                    response.EnsureSuccessStatusCode();
                    return response.Headers.GetValues("Set-Cookie").Single().Split(';')[0];
                }
                string first = await Other(100);
                for (int i = 0; i < 4200; i++) await SignIn();
                await Other(101);
                http.DefaultRequestHeaders.Add("Cookie", first);
                await Missing(own); // Signed in, but a different owner.
                http.DefaultRequestHeaders.Remove("Cookie");
                for (uint i = 102; i <= 4192; i++) await Other(i);
                http.DefaultRequestHeaders.Add("Cookie", first);
                await Unauthorized(own);
                http.DefaultRequestHeaders.Remove("Cookie");
            }
            string oldest = await SignIn();
            string cookie = await SignIn();
            for (int i = 0; i < 3; i++) await SignIn();
            http.DefaultRequestHeaders.Add("Cookie", oldest);
            await Unauthorized(own);
            http.DefaultRequestHeaders.Remove("Cookie");
            http.DefaultRequestHeaders.Add("Cookie", cookie);
            using (var retained = await http.GetAsync(own)) retained.EnsureSuccessStatusCode();
            http.DefaultRequestHeaders.Remove("Cookie");
            try
            {
                if (await stalled.GetStream().ReadAsync(new byte[1]).AsTask().WaitAsync(TimeSpan.FromSeconds(2)) != 0)
                    throw new Exception("Expected incomplete body deadline");
            }
            catch (IOException) { }
            var waiting = Enumerable.Range(0, 16).Select(_ => new TcpClient()).ToList();
            try
            {
                foreach (var peer in waiting)
                {
                    await peer.ConnectAsync(IPAddress.Loopback, port);
                    await peer.GetStream().WriteAsync("POST /svo/account/SP_Login_Submit_MAG.do HTTP/1.0\r\nContent-Length: 128\r\n\r\nshort"u8.ToArray());
                }
                cookie = await SignIn();
                http.DefaultRequestHeaders.Add("Cookie", cookie);
                using var complete = await http.GetAsync(own);
                complete.EnsureSuccessStatusCode();
                http.DefaultRequestHeaders.Remove("Cookie");
            }
            finally { foreach (var peer in waiting) peer.Dispose(); }
            if (cookie == await SignIn()) throw new Exception("Reused session");
            http.DefaultRequestHeaders.Add("Cookie", cookie + "1");
            await Unauthorized(own);
            http.DefaultRequestHeaders.Remove("Cookie");
            http.DefaultRequestHeaders.Add("Cookie", cookie);
            foreach (int family in Enumerable.Range(0, 8))
            {
                var xml = await http.GetStringAsync((family % 2 == 0 ? "svo/" : "") + stats + $"?PlayerID=1&gameMode={family}");
                var rows = XElement.Parse(xml).Elements().Single().Elements("stat").ToDictionary(e => e.Attribute("name")!.Value, e => e.Value);
                if (rows.Count != 4 || (family < 2 ? rows["A"] != "4" || rows["B"] != "2" || rows["C"] != "0" || rows["D"] != "0"
                    : rows["One"] != "2" || rows["Two"] != "8" || rows["Three"] != "4" || rows["Four"] != "50"))
                    throw new Exception("Career download");
            }
            if (!(await http.GetByteArrayAsync(award)).SequenceEqual(new byte[] { 1 })) throw new Exception("Awards route");
            await Missing(award.Replace("ID=1", "ID=2"));
            foreach (var query in new[] { "?PlayerID=2&gameMode=0", "?PlayerID=1&gameMode=8", "?PlayerID=1&gameMode=-1",
                "?PlayerID=1&gameMode=0&PlayerID=1", "?PlayerID=1&gameMode=0&unknown=1", "?PlayerID=00000000001&gameMode=0" }) await Missing(stats + query);
            using var logout = await http.GetAsync("account/Account_Logout.do");
            logout.EnsureSuccessStatusCode();
            await Unauthorized(own);
            if (logs.Any(line => line.Contains("synthetic", StringComparison.OrdinalIgnoreCase) || line.Contains(cookie)))
                throw new Exception("Sensitive data in log");
        }
        finally { File.Delete(path); }
    }

    public static async Task StalledRead(LocalCharacterStore store, Action release)
    {
        using var signer = ECDsa.Create(ECCurve.NamedCurves.nistP256);
        long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        byte[] ticket = PortalTicketChecks.Sign(signer, PortalTicketChecks.Unsigned(2, now - 10, now + 600, 99,
            new byte[16], "local-test", "Alpha"));
        var verifier = new MagPortalTicketVerifier(new Dictionary<byte, byte[]> { [2] = signer.ExportSubjectPublicKeyInfo() }, "local-test");
        using var endpoint = new MagCareerEndpoint(IPAddress.Loopback, 0, store,
            """{"characters":{"14":"A"}}"""u8.ToArray(), verifier, _ => { }, c => new[] { (byte)c.CareerStatistics[14] });
        using var http = new HttpClient(new HttpClientHandler { UseProxy = false, UseCookies = false }) {
            BaseAddress = new Uri($"http://127.0.0.1:{endpoint.Start()}/"), Timeout = TimeSpan.FromSeconds(2)
        };
        const string stats = "stats/Stats_CareerStatsByID.do?PlayerID=1&gameMode=0";
        const string login = "account/SP_Login_Submit_MAG.do";
        using var signed = await http.PostAsync(login, new ByteArrayContent(ticket));
        http.DefaultRequestHeaders.Add("Cookie", signed.Headers.GetValues("Set-Cookie").Single().Split(';')[0]);
        var blocked = Enumerable.Range(0, 18).Select(_ => http.GetAsync(stats)).ToArray();
        using var retry = await http.PostAsync(login, new ByteArrayContent(ticket));
        retry.EnsureSuccessStatusCode();
        foreach (var reply in await Task.WhenAll(blocked))
            using (reply)
                if (reply.StatusCode != HttpStatusCode.Unauthorized) throw new Exception("Expected client retry on stalled read");
        release();
        if (XElement.Parse(await http.GetStringAsync(stats)).Value != "3") throw new Exception("Career read did not recover");
        var awards = await http.GetByteArrayAsync("stats/Stats_BinaryStatsDownload_Submit.do?accountID=1&gameMode=0&blobType=1");
        if (!awards.SequenceEqual(new byte[] { 3 })) throw new Exception("Awards read did not recover");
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
                    Check(bridge.Latest("hello")["career_statistics"] == null, "Startup advertised statistics prematurely");
                    await ((Task)typeof(LocalDmeHost).GetMethod("PollReceiptsAsync", HostInternals)!
                        .Invoke(host, new object[] { true, false })!).WaitAsync(AdmissionTimeout);
                    Check(bridge.Latest("hello")["career_statistics"]?.GetValue<bool>() ==
                        (protocol == 1793 && supports ? true : (bool?)null), "Wrong receipt poll opt-in");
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
                        File.Delete(Path.Combine(directory, $"stats-{protocol}-{supports}.json"));
                        reward["reward_id"] = "orphan-sheet";
                        Check(Parse(response, out var orphan), "Synthetic orphan receipt");
                        await InvokeHost(host, "SettleRewardsAsync", orphan).WaitAsync(AdmissionTimeout);
                        await ((Task)typeof(LocalDmeHost).GetField("_careerWorker", HostInternals)!.GetValue(host)!).WaitAsync(AdmissionTimeout);
                        Check(bridge.Latest("progression_committed")["reward_id"]!.GetValue<string>() == "orphan-sheet",
                            "Permanent ownership refusal kept the sheet pending");
                    }
                    else Check(stored.CareerStatistics == null && !bridge.Requests.Any(r =>
                        r["op"]!.GetValue<string>() == "progression_committed"), "Legacy statistics receipt committed");
                }, supports ? new[] { "career_statistics_v1" } : Array.Empty<string>()).GetAwaiter().GetResult();
            }
        }
        finally { settings.MagProtocolVersion = previous; }
    });
}
