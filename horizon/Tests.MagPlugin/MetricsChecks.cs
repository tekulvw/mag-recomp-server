using System.Globalization;
using System.Net;
using System.Net.Sockets;
using System.Text;
using RT.Models;
using Server.Dme.Models;
using Server.Medius;

// The optional metrics endpoint: configuration, text format, HTTP surface and echo timing.
// Worlds, versions and timings are invented; no sample may name a player. Match, queue and
// admission totals are checked where the registry scenario drives them (RegistryCoordinationChecks).
internal static class MetricsChecks
{
    static void Check(bool value, string message) { if (!value) throw new Exception(message); }

    /// <summary>One sample's value; zero while its series does not exist.</summary>
    internal static double Value(string text, string series)
    {
        var line = text.Split('\n').SingleOrDefault(l => l.StartsWith(series + " ", StringComparison.Ordinal));
        return line == null ? 0 : double.Parse(line[(series.Length + 1)..], CultureInfo.InvariantCulture);
    }

    public static void Settings()
    {
        Check(MagMetricsEndpoint.Load(_ => null) == null && MagMetricsEndpoint.Load(_ => " ") == null, "Metrics are off unless configured");
        Check(MagMetricsEndpoint.Load(name => name == "MAG_METRICS_LISTEN" ? "0.0.0.0:9464" : null).Equals(new IPEndPoint(IPAddress.Any, 9464)),
            "A listen address is read from MAG_METRICS_LISTEN");
        foreach (var invalid in new[] { "9464", "0.0.0.0", "localhost:9464", "0.0.0.0:0", "0.0.0.0:99999" })
        {
            string error = null;
            try { MagMetricsEndpoint.Load(_ => invalid); }
            catch (ArgumentException e) { error = e.Message; }
            Check(error?.Contains("MAG_METRICS_LISTEN") == true, "An invalid listen address must be refused by name: " + invalid);
        }
    }

    public static void Totals()
    {
        var metrics = new MagMetrics();
        metrics.RoundTrip("a\"b\\c\nd", TimeSpan.FromMilliseconds(60));
        metrics.RoundTrip("a\"b\\c\nd", TimeSpan.FromSeconds(9));
        metrics.MatchFinished("sabotage", 0, "defender_victory", TimeSpan.FromMinutes(12));
        metrics.MatchFinished("sabotage", 0, "defender_victory", null);
        metrics.MatchFinished("escalation", 4, "team_2_victory", null);
        metrics.QueueWait(5, TimeSpan.FromSeconds(20), 3);
        metrics.Admission("sabotage", 2);
        metrics.Released("sabotage", false, "transport_closed");
        var culture = CultureInfo.CurrentCulture;
        string text;
        try { CultureInfo.CurrentCulture = new CultureInfo("de-DE"); text = metrics.Render(); }
        finally { CultureInfo.CurrentCulture = culture; }
        const string world = "world=\"a\\\"b\\\\c\\nd\"";
        Check(Value(text, $"mag_player_round_trip_seconds_bucket{{{world},le=\"0.05\"}}") == 0 &&
            Value(text, $"mag_player_round_trip_seconds_bucket{{{world},le=\"0.075\"}}") == 1 &&
            Value(text, $"mag_player_round_trip_seconds_bucket{{{world},le=\"2.5\"}}") == 1 &&
            Value(text, $"mag_player_round_trip_seconds_bucket{{{world},le=\"+Inf\"}}") == 2 &&
            Math.Abs(Value(text, $"mag_player_round_trip_seconds_sum{{{world}}}") - 9.06) < 1e-9, "Round trips fill cumulative buckets");
        Check(Value(text, "mag_matches_finished_total{world=\"sabotage\",mode=\"sabotage\",winner=\"defender\"}") == 2 &&
            Value(text, "mag_match_duration_seconds_count{world=\"sabotage\",mode=\"sabotage\"}") == 1, "A match of unknown length still counts");
        Check(Value(text, "mag_matches_finished_total{world=\"escalation\",mode=\"escalation\",winner=\"team_2\"}") == 1, "A three-faction match names its winning team");
        Check(Value(text, "mag_queue_wait_seconds_count{mode=\"interdiction\"}") == 3, "A party waits once per human");
        Check(Value(text, "mag_admissions_total{world=\"sabotage\",result=\"refused\"}") == 1 &&
            Value(text, "mag_player_releases_total{world=\"sabotage\",phase=\"match\",reason=\"transport_closed\"}") == 1, "Admissions and releases");
        Check(Value(text, "mag_metrics_failures_total") == 0, "No sample was lost");
        Format(text);
        // The process-wide instance is built by static initialization, not by the test.
        MagMetrics.Shared.RoundTrip("synthetic-shared", TimeSpan.FromMilliseconds(1));
        Check(MagMetrics.Shared.Render().Contains("mag_player_round_trip_seconds_count{world=\"synthetic-shared\"} 1\n") &&
            Value(MagMetrics.Shared.Render(), "mag_metrics_failures_total") == 0, "The shared instance records");
    }

    static void Format(string text)
    {
        Check(text.EndsWith('\n') && !text.Contains('\r'), "Lines end with a newline");
        var types = text.Split('\n').Where(l => l.StartsWith("# TYPE ")).Select(l => l.Split(' ')[2]).ToArray();
        Check(types.Distinct().Count() == types.Length, "Each metric is declared once");
        foreach (var line in text.Split('\n').Where(l => l.Length != 0 && l[0] != '#'))
            Check(types.Any(name => line.StartsWith(name)), "Undeclared metric: " + line);
    }

    public static void Status()
    {
        var match = new MagWorldMatchStatus("synthetic-profile", 2, 1, 2, 9, 5, 4, 32, 247, 256);
        var worlds = new[]
        {
            new MagWorldStatus("domination", "open", new[] { 2 }, 32, match, 0),
            new MagWorldStatus("sabotage", "faulted", new[] { 0 }, 64, null, 0),
        };
        var ports = new MagDmePortBudget(MagDmePortBudget.FirstPort + 31, null);
        using var lease = ports.TryAcquire();
        var text = MagMetrics.RenderStatus(worlds, new[] { 1, 0, 2 }, 9, ports, "1.2.3");
        Check(Value(text, "mag_players_online") == 9 && Value(text, "mag_queue_humans{mode=\"domination\"}") == 2 &&
            Value(text, "mag_dme_ports_in_use") == 1 && Value(text, "mag_dme_ports_capacity") == 32 &&
            Value(text, "mag_medius_build_info{version=\"1.2.3\"}") == 1, "Server gauges");
        Check(Value(text, "mag_world_open{world=\"domination\",state=\"open\"}") == 1 &&
            text.Contains("mag_world_open{world=\"sabotage\",state=\"faulted\"} 0\n"), "World state gauges");
        Check(Value(text, "mag_match_humans{world=\"domination\",mode=\"domination\",side=\"attacker\"}") == 5 &&
            Value(text, "mag_match_humans{world=\"domination\",mode=\"domination\",side=\"defender\"}") == 4 &&
            Value(text, "mag_match_bots{world=\"domination\",mode=\"domination\"}") == 247 &&
            !text.Contains("mag_match_bots{world=\"sabotage\""), "Match gauges exist only for a running match");
        var three = new MagWorldStatus("escalation", "open", new[] { 4 }, 32,
            new MagWorldMatchStatus("synthetic-three", 4, 0, 1, 6, 3, 2, 32, 90, 96, FactionHumans: new[] { 3, 2, 1 }), 0);
        var teams = MagMetrics.RenderStatus(new[] { three }, new int[3], 6, ports, null);
        Check(Value(teams, "mag_match_humans{world=\"escalation\",mode=\"escalation\",side=\"team_0\"}") == 3 &&
            Value(teams, "mag_match_humans{world=\"escalation\",mode=\"escalation\",side=\"team_2\"}") == 1 && !teams.Contains("side=\"attacker\""),
            "A three-faction match reports every team and no attacker");
        Check(!text.Contains("synthetic-profile"), "Match identity stays out of the metrics");
        Format(text);
        var unknown = MagMetrics.RenderStatus(Array.Empty<MagWorldStatus>(), new int[3], null, MagDmePortBudget.Unbounded(), null);
        Check(!unknown.Contains("\nmag_players_online ") && !unknown.Contains("\nmag_dme_ports_capacity "), "Unknown values are absent, not zero");
    }

    /// <summary>An extra 2.12 world has no worker ID: starting it names it, so it is not counted as the main world.</summary>
    public static void ExtraWorldNames()
    {
        var loopback = new LocalDmeHostOptions(20231, 1, 1, 32, new[] { 0, 0 }, null, IPAddress.Loopback, 10073);
        // Never read or written: no character joins.
        var store = new LocalCharacterStore(Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N"), "characters.json"));
        LocalDmeHost Host(LocalDmeHostOptions options) => new(new GameplayBridge("127.0.0.1", 9), store, options);
        LocalDmeHost extra = null;
        var worlds = new MagLocalGameplayWorlds(Host(loopback), new[] { new MagExtraWorldSpec(1, "acquisition", () => extra = Host(loopback)) },
            20231, IPAddress.Loopback, 1793, null);
        const System.Reflection.BindingFlags hidden = System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic;
        var started = ((Array)typeof(MagLocalGameplayWorlds).GetField("_extras", hidden)!.GetValue(worlds)!).GetValue(0);
        typeof(MagLocalGameplayWorlds).GetField("_manager", hidden)!.SetValue(worlds, new Server.Dme.MediusManager(20231) { LocalOnly = true });
        // Its worker cannot be reached, so the start fails after the world is named.
        ((Task)typeof(MagLocalGameplayWorlds).GetMethod("StartExtraAsync", hidden)!.Invoke(worlds, new[] { started })!).GetAwaiter().GetResult();
        Check(extra?.MetricsWorld == "acquisition" && worlds.Main.MetricsWorld == "gameplay", "An extra world was counted as the main world");
    }

    public static void Endpoint() => EndpointAsync().GetAwaiter().GetResult();

    static async Task EndpointAsync()
    {
        await using var endpoint = new MagMetricsEndpoint(new IPEndPoint(IPAddress.Loopback, 0), () => "synthetic 1\n");
        endpoint.Start();
        async Task<string> Exchange(string request)
        {
            using var client = new TcpClient();
            await client.ConnectAsync(endpoint.LocalEndPoint);
            await client.GetStream().WriteAsync(Encoding.ASCII.GetBytes(request));
            using var reader = new StreamReader(client.GetStream());
            return await reader.ReadToEndAsync().WaitAsync(TimeSpan.FromSeconds(10));
        }
        string taken = null;
        try { new MagMetricsEndpoint(endpoint.LocalEndPoint, () => "").Start(); }
        catch (InvalidOperationException e) { taken = e.Message; }
        Check(taken?.Contains("MAG_METRICS_LISTEN") == true, "A port in use is refused by name");
        using var silent = new TcpClient();
        await silent.ConnectAsync(endpoint.LocalEndPoint);
        var reply = await Exchange("GET /metrics?x=1 HTTP/1.1\r\nHost: synthetic\r\n\r\n");
        Check(reply.StartsWith("HTTP/1.1 200 OK\r\n") && reply.Contains("Content-Type: text/plain; version=0.0.4; charset=utf-8\r\n") &&
            reply.Contains("Content-Length: 12\r\n") && reply.EndsWith("\r\n\r\nsynthetic 1\n"), "A scrape beside a silent client");
        Check((await Exchange("GET /admin/v1/status HTTP/1.1\r\n\r\n")).StartsWith("HTTP/1.1 404 "), "Only /metrics is served");
        Check((await Exchange("POST /metrics HTTP/1.1\r\n\r\n")).StartsWith("HTTP/1.1 405 "), "Only GET is served");
        Check((await Exchange("nonsense\r\n\r\n")).StartsWith("HTTP/1.1 400 "), "A malformed request is refused");
    }

    public static void RoundTrips()
    {
        var client = new ClientObject("synthetic-session", null, 0);
        var measured = new List<TimeSpan>();
        client.RoundTripMeasured = measured.Add;
        client.QueueServerEcho();
        Check(client.TcpSendMessageQueue.TryDequeue(out var sent) && sent is RT_MSG_SERVER_ECHO, "The echo is queued unchanged");
        var echo = (RT_MSG_SERVER_ECHO)sent;
        client.OnRecvServerEcho(new RT_MSG_SERVER_ECHO { UnixTimestamp = echo.UnixTimestamp - 5 });
        Check(measured.Count == 0, "A stale or invented echo is not a measurement");
        Thread.Sleep(30);
        client.OnRecvServerEcho(echo);
        client.OnRecvServerEcho(echo);
        // Whole-second wire timestamps would report anything up to a second here.
        Check(measured.Count == 1 && measured[0] >= TimeSpan.FromMilliseconds(25) && measured[0] < TimeSpan.FromMilliseconds(900) &&
            client.LatencyMs == (uint)measured[0].TotalMilliseconds, "Each echo is timed once, by this server's clock");
    }
}
