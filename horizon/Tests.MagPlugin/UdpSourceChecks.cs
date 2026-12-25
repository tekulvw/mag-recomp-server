using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using DotNetty.Common.Internal.Logging;
using DotNetty.Transport.Channels.Embedded;
using Microsoft.Extensions.Logging;
using RT.Common;
using RT.Models;
using Server.Dme;
using Server.Dme.Models;
using DmeProgram = Server.Dme.Program;

// Synthetic checks of what the DME does when a client's UDP source changes: loopback sockets,
// invented IDs and payloads; no capture or game data.
internal static class UdpSourceChecks
{
    internal const int App = 20231, Version = 112;
    static void Check(bool ok, string message) { if (!ok) throw new Exception(message); }

    /// <summary>The counters behind the log line: first refusal at once, then one line per interval.</summary>
    public static void Counting()
    {
        var drops = new UdpSourceDrops();
        Check(drops.Flush(0) == null, "a line without a refusal");
        Check(drops.Refused(true, false, 5) == "dropped=1 total=1 connects=0 address=same known_source_silent_ms=never_sent", "refusal before any accepted message");
        drops = new UdpSourceDrops();
        drops.FromKnownSource(1_000);
        Check(drops.Refused(true, false, 1_040) == "dropped=1 total=1 connects=0 address=same known_source_silent_ms=40", "first refusal is logged at once");
        for (int i = 0; i < 500; i++)
            Check(drops.Refused(true, i == 3, 1_041 + i) == null, "a second line inside the interval");
        Check(drops.Refused(true, false, 1_040 + UdpSourceDrops.LogIntervalMs) ==
            "dropped=501 total=502 connects=1 address=same known_source_silent_ms=10040", "the interval's refusals are summed");
        Check(drops.Flush(12_000) == null, "nothing pending after a line");
        drops.Refused(false, false, 12_001);
        Check(drops.Flush(12_002) == "dropped=1 total=503 connects=0 address=different known_source_silent_ms=11002", "the rest is reported at the end");
        drops.Refused(false, false, 12_003); drops.Refused(true, false, 12_004);
        Check(drops.Flush(12_005).Contains(" address=mixed "), "sources at the same and another address");
    }

    /// <summary>When a client counts as moved for good: every condition, and what must not count.</summary>
    public static void Moved()
    {
        const int Silent = UdpSourceDrops.MovedKnownSilentMs, Sending = UdpSourceDrops.MovedNewSourceMs, Gap = UdpSourceDrops.MovedMaxGapMs;
        const int KeepAlive = 15_000;
        EndPoint port = new IPEndPoint(IPAddress.Loopback, 1001), other = new IPEndPoint(IPAddress.Loopback, 1002);
        Check(Silent > 2 * KeepAlive && Sending < Silent && Gap < Sending, "the limits lost their order");
        // The time of the first message that counts as a move, or null.
        long? First(long from, long to, long step, Func<UdpSourceDrops, long, bool> message)
        {
            var drops = new UdpSourceDrops();
            drops.FromKnownSource(0);
            for (long now = from; now <= to; now += step) if (message(drops, now)) return now;
            return null;
        }
        bool Send(UdpSourceDrops drops, EndPoint source, long now, bool same = true) => drops.HasMoved(source, same, now, out _);

        // A move: one new port continues where the known source stopped, at either rate a client sends at.
        Check(First(50, 100_000, 50, (d, now) => Send(d, port, now)) == Silent, "a move ends once the known source was silent long enough");
        Check(First(1_000, 100_000, 1_000, (d, now) => Send(d, port, now)) == Silent, "an idle player's move");
        var moved = new UdpSourceDrops();
        moved.FromKnownSource(0);
        string evidence = null;
        for (long now = 1_000; now <= Silent; now += 1_000) moved.HasMoved(port, true, now, out evidence);
        Check(evidence == $"known_source_silent_ms={Silent} new_source_ms={Silent - 1_000}", "the evidence: " + evidence);

        // Forged packets never end a player whose real source still sends anything, however rarely.
        const int Hour = 3_600_000;
        Check(First(100, Hour, 100, (d, now) => { if (now % KeepAlive == 0) d.FromKnownSource(now); return Send(d, port, now); }) == null,
            "forged packets ended a player who sends only keep-alives");
        Check(First(100, Hour, 100, (d, now) => { if (now % (2 * KeepAlive) == 0) d.FromKnownSource(now); return Send(d, port, now); }) == null,
            "forged packets ended a player who lost every second keep-alive");

        Check(First(100, Hour, 100, (d, now) => Send(d, port, now, same: false)) == null, "another address counted as a move");
        Check(!Send(new UdpSourceDrops(), port, Hour), "a source counted before the first was accepted");

        // A long silence alone is not enough: the new source must keep sending, without long pauses.
        Check(First(Hour, 2 * Hour, 1_000, (d, now) => Send(d, port, now)) == Hour + Sending, "the new source's time was not required");
        Check(First(Gap + 1, Hour, Gap + 1, (d, now) => Send(d, port, now)) == null, "packets with long pauses counted as a move");
        Check(First(Gap, Hour, Gap, (d, now) => Send(d, port, now)) == Silent, "packets without long pauses did not count");

        // A second stray source neither resets nor replaces the one being followed; a source that stopped is replaced.
        Check(First(500, 100_000, 500, (d, now) => Send(d, now % 1_000 == 0 ? other : port, now)) is >= Silent and <= Silent + 500,
            "another source hid a move");
        Check(First(1_000, 100_000, 1_000, (d, now) => Send(d, now <= 30_000 ? port : other, now)) == 30_000 + Gap + 1_000 + Sending,
            "a client that moved twice");

        // A stalled server loop reads a talking player's queued messages late; a forged one may be first in line.
        var stalled = new UdpSourceDrops();
        stalled.FromKnownSource(0);
        for (long now = 100; now <= 4_000; now += 100) Check(!Send(stalled, port, now), "forged packets before a stall");
        for (int i = 0; i < 100; i++) Check(!Send(stalled, port, 4_000 + 2 * Silent), "a stalled loop's backlog counted as a move");
        stalled.FromKnownSource(4_000 + 2 * Silent);
        Check(!Send(stalled, port, 4_001 + 2 * Silent), "the known source's backlog did not count");
    }

    /// <summary>A bound client's messages from a new port, a stranger, a replay and flapping sources
    /// are all refused; the first source keeps working and keeps the server's traffic.</summary>
    public static void ChangedSource() => Run().GetAwaiter().GetResult();

    static async Task Run()
    {
        var (settings, tcp, plugins, sink, voice) = (DmeProgram.Settings, DmeProgram.TcpServer, DmeProgram.Plugins, DmeProgram.LocalGameplay, VoiceRelayOptions.Current);
        var rsa = Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey;
        var log = new CapturedLog();
        InternalLoggerFactory.DefaultFactory.AddProvider(log);
        UdpServer server = null;
        try
        {
            int port;
            using (var probe = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0))) port = ((IPEndPoint)probe.Client.LocalEndPoint).Port;
            var clients = new FixtureTcpServer();
            var gameplay = new RecordingSink();
            DmeProgram.Settings = new Server.Dme.Config.ServerSettings { UDPPort = port, UDPPortLast = port };
            Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = new Server.Medius.Config.ServerSettings().DefaultKey;
            DmeProgram.TcpServer = clients;
            DmeProgram.Plugins = new Server.Plugins.PluginsManager(Path.Combine(Path.GetTempPath(), "mag-absent-" + Guid.NewGuid().ToString("N")));
            DmeProgram.LocalGameplay = gameplay;
            VoiceRelayOptions.Current = new VoiceRelayOptions(true, VoiceRelayTier.All);

            var world = new World(new Server.Dme.MediusManager(App) { LocalOnly = true }, App, 4);
            var player = new ClientObject("synthetic-session", world, 2) { ApplicationId = App, MediusVersion = Version, ScertId = 41 };
            clients.Add(player);
            player.OnTcpConnected(new EmbeddedChannel());
            player.OnConnectionCompleted();
            server = new UdpServer(player);
            await server.Start();
            var target = new IPEndPoint(IPAddress.Loopback, server.Port);

            using var original = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
            using var moved = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
            using var stranger = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0));
            var others = new[] { moved, stranger };
            int refused = 0;

            byte[] Connect(ushort playerId, ushort scertId) => Wire(new RT_MSG_CLIENT_CONNECT_AUX_UDP
            {
                WorldId = (uint)world.WorldId, ApplicationId = App, EndPoint = new IPEndPoint(IPAddress.Any, 0), PlayerId = playerId, ScertId = scertId
            });
            async Task Accepted(UdpClient from, byte[] datagram, string what)
            {
                int before = gameplay.Received.Count;
                await from.SendAsync(datagram, datagram.Length, target);
                await Until(server, () => gameplay.Received.Count > before, what);
                Check(gameplay.Received.Count == before + 1 && server.SourceDrops.Total == refused, what);
            }
            async Task Refused(UdpClient from, byte[] datagram, string what)
            {
                int before = gameplay.Received.Count;
                await from.SendAsync(datagram, datagram.Length, target);
                refused++;
                await Until(server, () => server.SourceDrops.Total >= refused, what);
                Check(server.SourceDrops.Total == refused && gameplay.Received.Count == before, what);
            }
            // Server traffic reaches the original source and no other.
            async Task ServerTrafficStays(string what)
            {
                server.Send(new RT_MSG_SERVER_PLUGIN_TO_APP { PluginId = 1, Payload = new byte[] { 0, 8, 1 } });
                await server.HandleOutgoingMessages();
                await original.ReceiveAsync().WaitAsync(TimeSpan.FromSeconds(5));
                Check(others.All(socket => socket.Available == 0), what);
            }

            await original.SendAsync(Connect(2, 41), Connect(2, 41).Length, target);
            await Until(server, () => player.RemoteUdpEndpoint != null, "the first UDP connect was not accepted");
            await original.ReceiveAsync().WaitAsync(TimeSpan.FromSeconds(5));
            await Accepted(original, Update(1), "an update from the bound source");
            await ServerTrafficStays("server traffic before a change");

            // The freeze: the same client continues its own sequence from a new port.
            await Refused(moved, Update(2), "an update from a new port");
            await Refused(moved, Update(3), "the next update from a new port");
            await Refused(moved, Connect(2, 41), "a second connect with the right IDs from a new port");
            await Refused(moved, Voice(), "voice from a new port");
            await ServerTrafficStays("server traffic after the client's port changed");

            // Someone else: wrong IDs, a guessed sequence, and the client's own bytes replayed.
            await Refused(stranger, Connect(3, 42), "a connect naming another client");
            await Refused(stranger, Connect(2, 41), "a replayed connect");
            await Refused(stranger, Update(1), "a replayed update");
            await Refused(stranger, Update(4), "a guessed next update");
            await ServerTrafficStays("server traffic after a stranger's packets");

            // Two sources taking turns: the bound one works throughout and nothing moves.
            for (uint i = 0; i < 5; i++)
            {
                await Accepted(original, Update(10 + 2 * i), "the bound source while another sends");
                await Refused(moved, Update(11 + 2 * i), "the other source while the bound one sends");
                await ServerTrafficStays("server traffic while two sources alternate");
            }
            await Accepted(original, Voice(), "voice from the bound source");
            Check(gameplay.Received.Count(entry => entry == "voice") == 1, "voice reached the relay other than from the bound source");

            var lines = log.Lines(UdpSourceDrops.LogPrefix);
            Check(lines.Count == 1, $"{lines.Count} log lines inside one interval");
            await server.Stop();
            server = null;
            lines = log.Lines(UdpSourceDrops.LogPrefix);
            Check(lines.Count == 2 && lines[0].StartsWith($"{UdpSourceDrops.LogPrefix} player=(worldId:{world.WorldId},clientId:2) dropped=1 total=1 connects=0 address=same known_source_silent_ms=") &&
                lines[1].Contains($" dropped={refused - 1} total={refused} connects=3 address=same ") && lines.All(line => line.EndsWith(" tcp=active")), string.Join("\n", lines));
            Check(lines.All(line => !Regex.IsMatch(line, @"\d+\.\d+\.\d+\.\d+") && !line.Contains(player.Token) && !line.Contains("synthetic-session")),
                "the log line names an address, token or session");
        }
        finally
        {
            log.Enabled = false;
            if (server != null) await server.Stop();
            (DmeProgram.Settings, DmeProgram.TcpServer, DmeProgram.Plugins, DmeProgram.LocalGameplay, VoiceRelayOptions.Current) = (settings, tcp, plugins, sink, voice);
            Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = rsa;
        }
    }

    internal static byte[] Wire(BaseScertMessage message) => message.Serialize(Version, null).Single();
    internal static byte[] Update(uint sequence) => Wire(new RT_MSG_CLIENT_APP_TO_PLUGIN
    {
        PluginId = 1, Payload = new byte[] { 0, 8, (byte)(sequence >> 24), (byte)(sequence >> 16), (byte)(sequence >> 8), (byte)sequence }
    });
    static byte[] Voice() => Wire(new RawScertMessage(VoiceTransport) { Contents = VoiceForwardingChecks.Uplink(20, 1, 37) });
    static readonly RT_MSG_TYPE VoiceTransport = Enum.GetValues<RT_MSG_TYPE>().First(id => VoiceGroupSend.IsTransport((byte)id));

    internal static async Task Until(UdpServer server, Func<bool> done, string what)
    {
        for (int i = 0; i < 500; i++)
        {
            await server.HandleIncomingMessages();
            if (done()) return;
            await Task.Delay(10);
        }
        throw new Exception("Timed out: " + what);
    }

    internal sealed class FixtureTcpServer : TcpServer
    {
        public void Add(ClientObject client) => _scertIdToClient[client.ScertId] = client;
    }

    sealed class RecordingSink : ILocalGameplaySink
    {
        public readonly List<string> Received = new List<string>();
        public bool TryBind(ClientObject client, RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP connect) => false;
        public bool CanUse(ClientObject client) => true;
        public void Connected(ClientObject client) { }
        public void Event(ClientObject client, string transport, byte rtType, byte? pluginId, byte[] payload) => Received.Add(transport);
        public void Voice(ClientObject client, string transport, byte rtType, byte[] body) => Received.Add("voice");
        public bool EndMovedSession(ClientObject client) => throw new Exception("a session was ended without a lasting move");
    }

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
