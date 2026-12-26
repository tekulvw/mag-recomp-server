using System.Text;
using DotNetty.Common.Internal.Logging;
using Microsoft.Extensions.Logging;
using RT.Common;
using RT.Models;
using Server.Dme;
using Server.Medius;

// Squad request checks: invented squads and characters. The only measured input is Measured, four messages
// of eleven bytes that say nothing but a squad, a client index and a request.
internal static class SquadRequestChecks
{
    static void Check(bool ok, string message) { if (!ok) throw new Exception(message); }

    /// <summary>A group send as a client builds it: one addressed group, then the message.</summary>
    public static byte[] Send(int group, params byte[] app) =>
        new byte[] { 0x81, (byte)group, (byte)(group >> 8), 0x01 }.Concat(app).ToArray();

    /// <summary>A game message in its wrapper, big-endian: class and type, inner length, target group.</summary>
    public static byte[] Wrap(int group, params byte[] inner) =>
        new byte[] { 0x02, 0x00, (byte)(inner.Length >> 8), (byte)inner.Length, (byte)(group >> 8), (byte)group }.Concat(inner).ToArray();

    /// <summary>The message inside a squad request: number, character and request, big-endian.</summary>
    static byte[] Inner(int character, int request) => new byte[] { 0x05, 0xDE, (byte)(character >> 8), (byte)character, (byte)request };

    /// <summary>A squad request as the client sends it.</summary>
    public static byte[] Request(int group, int character, int request) => Send(group, Wrap(group, Inner(character, request)));

    /// <summary>Whole group send bodies as a 2.12 client sent them on 2026-12-25: client index 0 in squad 16
    /// asked for backup, a medic, a pickup and a repair.</summary>
    static readonly byte[][] MeasuredSends = new[]
    {
        "812E000102000005002E05DE000000", "812E000102000005002E05DE000001", "812E000102000005002E05DE000002", "812E000102000005002E05DE000003",
    }.Select(Convert.FromHexString).ToArray();

    /// <summary>The measured messages from parsing to the bytes a receiver gets.</summary>
    public static void Measured()
    {
        const int first = 30, last = 61, group = 46;
        // Client 0 with 1 and 2 in squad 16; 3 in squad 17 of the same side; 4 on the other side in squad 0,
        // and 5, whose entry there names squad 16's group.
        var table = new VoiceRelayTable(new VoiceGroupsFrame(1, new[]
        {
            Entry(0, 1, group), Entry(1, 1, group), Entry(2, 1, group), Entry(3, 1, group + 1), Entry(4, 0, first), Entry(5, 0, group),
        }));
        for (int request = 0; request < MeasuredSends.Length; request++)
        {
            var body = MeasuredSends[request];
            Check(body.SequenceEqual(Request(group, 0, request)), $"request {request}: the checks build what the client sends");
            Check(GroupSend.TryParse(body, out var send) && send == new GroupSend(group, 4, 0x0200, 11, 0x05DE), $"request {request}: {send}");
            var decision = SquadRequestDecision.Decide(table, first, last, 0, send, body.AsSpan(send.AppOffset), true, _ => true, new RateAllowance(1, 1000), 0);
            Check(decision.Relayed && decision.Squad == 16 && decision.Request == request && decision.Recipients.SequenceEqual(new[] { 1, 2 }),
                $"request {request}: {SquadRequestDecision.Name(decision.Drop)} [{string.Join(",", decision.Recipients)}]");
            // The sender's index, little-endian, then the eleven bytes as they came.
            string wire = Convert.ToHexString(VoiceForwardingChecks.Body(SquadRequestMessage.Build(0, body, send)));
            Check(wire == "0000" + "02000005002E05DE00000" + request, $"request {request}: a receiver gets {wire}");
        }
    }

    public static void Options()
    {
        SquadRequestOptions From(string value) => SquadRequestOptions.FromEnvironment(name => name == SquadRequestOptions.Variable ? value : null);
        Check(From(null).Enabled && From("").Enabled && From("1").Enabled && !From("0").Enabled, "switch values");
        foreach (var bad in new[] { "on", "2", " 0", "false" })
        {
            bool refused = false;
            try { From(bad); } catch (ArgumentException) { refused = true; }
            Check(refused, $"accepted {SquadRequestOptions.Variable}='{bad}'");
        }

        var (voice, squad) = (VoiceRelayOptions.Current, SquadRequestOptions.Current);
        try
        {
            byte[] speech = VoiceForwardingChecks.Uplink(30, 1, 37), request = Request(30, 1, 0), other = Send(30, 0x01, 0x02), bare = Send(30, Inner(1, 0)), unreadable = { 0x81, 30 };
            void Handled(bool voiceOn, bool squadOn, bool speechHandled, bool restHandled)
            {
                VoiceRelayOptions.Current = new VoiceRelayOptions(voiceOn, VoiceRelayTier.All);
                SquadRequestOptions.Current = new SquadRequestOptions(squadOn);
                foreach (byte transport in new[] { VoiceGroupSend.Transport, VoiceGroupSend.TransportAlternate })
                {
                    Check(GroupSend.IsHandled(transport, speech) == speechHandled, $"voice={voiceOn} squad={squadOn}: voice packet");
                    foreach (var body in new[] { request, other, bare, unreadable, null })
                        Check(GroupSend.IsHandled(transport, body) == restHandled, $"voice={voiceOn} squad={squadOn}: other send");
                }
                Check(!GroupSend.IsHandled(3, request), "another transport message was handled");
            }
            Handled(false, false, false, false);
            Handled(false, true, false, true);
            Handled(true, false, true, true);
            Handled(true, true, true, true);
        }
        finally { (VoiceRelayOptions.Current, SquadRequestOptions.Current) = (voice, squad); }
    }

    public static void Parsing()
    {
        Check(GroupSend.TryParse(Request(33, 0x0102, 3), out var send) && send == new GroupSend(33, 4, 0x0200, 11, 0x05DE), $"request send: {send}");
        Check(SquadRequestMessage.TryParse(Request(33, 0x0102, 3).AsSpan(4), out var message) && message == new SquadRequestMessage(33, 0x0102, 3) && message.Known,
            $"request: {message}");
        Check(SquadRequestMessage.TryParse(Wrap(0x0102, Inner(1, 0)), out message) && message.Group == 0x0102, "the wrapper's group is big-endian");
        for (int request = 0; request <= 6; request++)
            Check(SquadRequestMessage.TryParse(Request(33, 1, request).AsSpan(4), out message) && message.Known == (request <= 5), $"request {request} known");
        var whole = Request(33, 1, 0)[4..];
        byte[] With(int at, byte value) { var changed = (byte[])whole.Clone(); changed[at] = value; return changed; }
        foreach (var bad in new[] { Array.Empty<byte>(), Inner(1, 0), whole[..^1], whole.Append((byte)0).ToArray(), With(0, 1), With(1, 1),
                     With(2, 1), With(3, 4), With(3, 6), With(6, 0xDE), Wrap(33, 0x05, 0xDE, 0, 1), Wrap(33, 0x05, 0xDE, 0, 1, 0, 0) })
            Check(!SquadRequestMessage.TryParse(bad, out _), "accepted " + Convert.ToHexString(bad));
        // The inner number needs the wrapper and its own two bytes; a wrong length does not hide it.
        Check(GroupSend.TryParse(Send(33, Inner(1, 0)), out send) && send == new GroupSend(33, 4, 0x05DE, 5), $"without the wrapper: {send}");
        Check(GroupSend.TryParse(Send(33, whole[..7]), out send) && send == new GroupSend(33, 4, 0x0200, 7), $"cut inside the inner number: {send}");
        Check(GroupSend.TryParse(Send(33, With(3, 9)), out send) && send.Inner == 0x05DE, $"a wrong length: {send}");
        Check(GroupSend.TryParse(VoiceForwardingChecks.Uplink(33, 1, 37), out send) && send.Message == VoiceGroupSend.VoiceType && send.Inner == -1, $"voice: {send}");
        // The address block: several groups are no single group, and short data has no message number.
        Check(GroupSend.TryParse(new byte[] { 0x81, 30, 0, 0x03, 0x05, 0xDE, 0, 1, 0 }, out send) && send.Group == -1 && send.Message == 0x05DE, "two groups");
        Check(GroupSend.TryParse(Send(30, 0x05), out send) && send.Group == 30 && send.Message == -1 && send.AppLength == 1, "one data byte");
        foreach (var bad in new byte[][] { null, Array.Empty<byte>(), new byte[] { 0x80, 30, 0 }, new byte[] { 0x81, 30 }, new byte[] { 0x82, 30, 0, 1 } })
            Check(!GroupSend.TryParse(bad, out _), "read an incomplete address block");
        // The receiver's form: a client app single from the sender with the message unchanged, wrapper included.
        var body = Request(33, 7, 2);
        GroupSend.TryParse(body, out send);
        var (source, app) = VoiceForwardingChecks.Listen(SquadRequestMessage.Build(7, body, send));
        Check(source == 7 && app.SequenceEqual(body[4..]), "receiver form");
        Check(!VoiceGroupSend.TryParse(body, out _), "a squad request parsed as voice");
    }

    static VoiceGroupsMember Entry(int player, int side, params int[] transmit) =>
        new VoiceGroupsMember($"synthetic-squad-reservation-{player:00}", (ushort)player, (byte)side, new[] { side }.Concat(transmit).Distinct().ToArray(), transmit);

    /// <summary>The squad numberings a request may meet: relay group of squad 0 and of the last squad.</summary>
    static readonly (int first, int last)[] Numberings =
    {
        (VoiceGroupNumbers.FirstSquad, VoiceGroupNumbers.LastSquad),
    };

    public static void Decisions()
    {
        foreach (var (first, last) in Numberings)
        {
            // Side 0: 1, 2 (leader, who also has a platoon group) and 3 in squad 5; 4 in squad 6 of the same
            // platoon; 5 unplaced. Side 1: 6 in squad 16, and 7, whose entry names squad 5's group.
            int own = first + 5;
            var table = new VoiceRelayTable(new VoiceGroupsFrame(1, new[]
            {
                Entry(1, 0, own), Entry(2, 0, 5, own), Entry(3, 0, own), Entry(4, 0, own + 1), Entry(5, 0), Entry(6, 1, first + 16), Entry(7, 1, own),
            }));
            SquadRequestDecision Decide(int sender, byte[] body, bool inMatch = true, Func<VoiceGroupsMember, bool> members = null,
                RateAllowance allowance = null, long now = 0, bool noTable = false)
            {
                Check(GroupSend.TryParse(body, out var send), "synthetic send");
                return SquadRequestDecision.Decide(noTable ? null : table, first, last, sender, send, body.AsSpan(send.AppOffset), inMatch,
                    members ?? (_ => true), allowance ?? new RateAllowance(1, 1000), now);
            }
            void Reaches(string what, SquadRequestDecision decision, params int[] recipients) =>
                Check(decision.Relayed && decision.Recipients.SequenceEqual(recipients), $"{what}: {SquadRequestDecision.Name(decision.Drop)} [{string.Join(",", decision.Recipients)}]");
            void Refused(string what, SquadRequestDecision decision, SquadRequestDrop drop) =>
                Check(decision.Drop == drop && decision.Recipients.Count == 0, $"{what}: {SquadRequestDecision.Name(decision.Drop)}");

            for (int request = 0; request <= 5; request++) Reaches($"request {request}", Decide(1, Request(own, 1, request)), 2, 3);
            Reaches("from the leader", Decide(2, Request(own, 2, 0)), 1, 3);
            Reaches("a squad of one", Decide(4, Request(own + 1, 4, 0)));
            Reaches("a member who left", Decide(1, Request(own, 1, 0), members: member => member.PlayerId != 3), 2);
            var decided = Decide(1, Request(own, 1, 2));
            Check(decided.Squad == 5 && decided.Request == 2, $"squad {decided.Squad} request {decided.Request}");

            Refused("not in a match", Decide(1, Request(own, 1, 0), inMatch: false), SquadRequestDrop.NotInMatch);
            Refused("no table", Decide(1, Request(own, 1, 0), noTable: true), SquadRequestDrop.NoSquadTable);
            Refused("not in the table", Decide(9, Request(own, 9, 0)), SquadRequestDrop.NoSquadTable);
            Refused("another squad", Decide(1, Request(own + 1, 1, 0)), SquadRequestDrop.NotOwnSquad);
            Refused("the leader's platoon group", Decide(2, Request(5, 2, 0)), SquadRequestDrop.NotOwnSquad);
            Refused("the team group", Decide(1, Request(0, 1, 0)), SquadRequestDrop.NotOwnSquad);
            Refused("unplaced", Decide(5, Request(own, 5, 0)), SquadRequestDrop.NotOwnSquad);
            Refused("two groups", Decide(1, new byte[] { 0x81, (byte)own, 0, 0x03 }.Concat(Request(own, 1, 0)[4..]).ToArray()), SquadRequestDrop.NotOwnSquad);
            Refused("another player's character", Decide(1, Request(own, 2, 0)), SquadRequestDrop.NotSender);
            Refused("another squad's group in the wrapper", Decide(1, Send(own, Wrap(own + 1, Inner(1, 0)))), SquadRequestDrop.GroupMismatch);
            Refused("a byte-swapped group in the wrapper", Decide(1, Send(own, Wrap(own << 8, Inner(1, 0)))), SquadRequestDrop.GroupMismatch);
            Refused("a byte-swapped character", Decide(1, Request(own, 0x0100, 0)), SquadRequestDrop.NotSender);
            foreach (int request in new[] { 6, 255 }) Refused("an unknown request", Decide(1, Request(own, 1, request)), SquadRequestDrop.UnknownRequest);
            Refused("no wrapper", Decide(1, Send(own, Inner(1, 0))), SquadRequestDrop.BadSize);
            Refused("a wrong length field", Decide(1, Send(own, Wrap(own, Inner(1, 0)).Select((value, at) => at == 3 ? (byte)4 : value).ToArray())), SquadRequestDrop.BadSize);
            Refused("a short message", Decide(1, Request(own, 1, 0)[..^1]), SquadRequestDrop.BadSize);
            Refused("a long message", Decide(1, Request(own, 1, 0).Append((byte)0).ToArray()), SquadRequestDrop.BadSize);

            // The rate is per sender; refused messages do not use it up.
            var rate = new RateAllowance(2, 1000);
            for (int i = 0; i < 5; i++) Refused("another squad", Decide(1, Request(own + 1, 1, 0), allowance: rate), SquadRequestDrop.NotOwnSquad);
            for (int i = 0; i < 2; i++) Reaches("within the burst", Decide(1, Request(own, 1, 0), allowance: rate), 2, 3);
            Refused("over the rate", Decide(1, Request(own, 1, 0), allowance: rate, now: 999), SquadRequestDrop.RateLimited);
            Reaches("another sender", Decide(2, Request(own, 2, 0), allowance: rate, now: 999), 1, 3);
            Reaches("after a refill", Decide(1, Request(own, 1, 0), allowance: rate, now: 1000), 2, 3);
            // Waypoints have the same allowance of their own: neither kind uses up the other's.
            for (int i = 0; i < 2; i++) Reaches("a waypoint", Decide(1, Request(own, 1, 5), allowance: rate, now: 1000), 2, 3);
            Refused("over the waypoint rate", Decide(1, Request(own, 1, 5), allowance: rate, now: 1000), SquadRequestDrop.RateLimited);
            Reaches("a request after waypoints", Decide(1, Request(own, 1, 0), allowance: rate, now: 2000), 2, 3);
            SquadRequestDecision.Forget(rate, 1);
            foreach (int request in new[] { 0, 5 })
                for (int i = 0; i < 2; i++) Reaches("a new occupant", Decide(1, Request(own, 1, request), allowance: rate, now: 2000), 2, 3);
        }
    }

    public static void OtherSends()
    {
        var counts = new OtherGroupSends();
        Check(counts.Note(0x0102, -1, 9, 1000) && !counts.Note(0x0102, -1, 9, 1001) && counts.Note(0x0102, -1, 10, 1002) && counts.Note(-1, -1, 2, 1003),
            "a new kind is logged at once, a known one is not");
        Check(!counts.Note(0x0102, -1, 9, 1003 + OtherGroupSends.LogIntervalMs - 1) && counts.Note(0x0102, -1, 9, 1003 + OtherGroupSends.LogIntervalMs), "one line a minute");
        Check(counts.ToString() == "unreadable/2B=1 0x0102/9B=4 0x0102/10B=1", "counts: " + counts);
        // Wrapped messages of one size are told apart by the number inside.
        var wrapped = new OtherGroupSends();
        Check(wrapped.Note(0x0200, 0x0123, 9, 1000) && wrapped.Note(0x0200, 0x0124, 9, 1001) && !wrapped.Note(0x0200, 0x0123, 9, 1002) && wrapped.Note(0x0200, -1, 7, 1003) &&
            wrapped.ToString() == "0x0200/7B=1 0x0200:0x0123/9B=2 0x0200:0x0124/9B=1", "wrapped counts: " + wrapped);
        for (int i = 0; i < 100; i++) counts.Note(0x0200, 0x2000 + i, 5, 70_000);
        Check(counts.ToString().Split(' ').Length == OtherGroupSends.MaxKinds + 1 && counts.ToString().EndsWith(" rest=71"), "the table is bounded: " + counts);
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

internal static partial class LeadershipProgressionChecks
{
    /// <summary>The host path, with the voice relay off and on: bound clients, a voice_groups table and
    /// requests through LocalDmeHost.Voice.</summary>
    public static void SquadRequestHost()
    {
        foreach (bool voiceOn in new[] { false, true }) SquadRequestHost(voiceOn);
    }

    static void SquadRequestHost(bool voiceOn) => WithDirectory(directory =>
    {
        const int firstSquad = VoiceGroupNumbers.FirstSquad;
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new PlainCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        foreach (var (account, name) in new[] { ("alpha", "Alpha"), ("bravo", "Bravo"), ("charlie", "Charlie"), ("delta", "Delta") })
            Create(store, account, name);
        Run().GetAwaiter().GetResult();

        async Task Run()
        {
            var settings = Server.Medius.Program.Settings;
            int previousApp = settings.MagApplicationId;
            settings.MagApplicationId = 20231;
            var (previousVoice, previousSquad, previousPlugins) = (VoiceRelayOptions.Current, SquadRequestOptions.Current, Server.Dme.Program.Plugins);
            VoiceRelayOptions.Current = new VoiceRelayOptions(voiceOn, VoiceRelayTier.All);
            SquadRequestOptions.Current = new SquadRequestOptions(true);
            Server.Dme.Program.Plugins = new Server.Plugins.PluginsManager(directory);
            var log = new SquadRequestChecks.CapturedLog();
            InternalLoggerFactory.DefaultFactory.AddProvider(log);
            try
            {
                await using var bridge = new FixtureBridge(new[] { VoiceRelayOptions.Capability });
                await using var host = new LocalDmeHost(bridge.Client, store);
                await MakeReady(host, bridge, 20231);
                async Task<(Server.Dme.Models.ClientObject client, string reservation)> Admit(string account)
                {
                    var session = MakeSession(store, 20231, account, store.ReadForAccount(account).Single().Id);
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, $"synthetic admission of {account}");
                    var reserve = bridge.Latest("reserve");
                    return (ConnectFixture(host, reserve), reserve["reservation_id"]!.GetValue<string>());
                }
                var alpha = await Admit("alpha");
                var bravo = await Admit("bravo");
                var charlie = await Admit("charlie");
                var delta = await Admit("delta");
                var everyone = new[] { alpha.client, bravo.client, charlie.client, delta.client };

                ulong revision = 0;
                void Table(params ((Server.Dme.Models.ClientObject client, string reservation) who, int side, int squad)[] members)
                {
                    var frame = "{\"v\":2,\"request_id\":\"synthetic\",\"ok\":true,\"error\":null,\"messages\":[],\"voice_groups\":{\"revision\":" + ++revision + ",\"members\":[" +
                        string.Join(",", members.Select(m => $"{{\"reservation_id\":\"{m.who.reservation}\",\"player_id\":{m.who.client.DmeId},\"side\":{m.side}," +
                            $"\"listen\":[{m.side},{firstSquad + m.squad}],\"transmit\":[{firstSquad + m.squad}]}}")) + "]}}";
                    Check(GameplayBridgeResponseCodec.TryParse(Encoding.UTF8.GetBytes(frame), "synthetic", true, out var reply) && reply.VoiceGroups != null, "synthetic voice_groups frame");
                    var gate = typeof(LocalDmeHost).GetField("_gate", HostInternals)!.GetValue(host)!;
                    lock (gate) typeof(LocalDmeHost).GetMethod("ApplyVoiceGroups", HostInternals)!.Invoke(host, new object[] { reply });
                    Check(host.VoiceTable?.Revision == revision, $"the host keeps the table with voice={voiceOn}");
                }
                List<BaseScertMessage> Drain(Server.Dme.Models.ClientObject client)
                {
                    var messages = new List<BaseScertMessage>();
                    while (client.TcpSendMessageQueue.TryDequeue(out var message)) messages.Add(message);
                    return messages;
                }
                string Last(string prefix) => log.Lines(prefix).LastOrDefault() ?? "no line";
                void Reaches(Server.Dme.Models.ClientObject sender, byte[] body, string what, params Server.Dme.Models.ClientObject[] receivers)
                {
                    foreach (var client in everyone) Drain(client);
                    host.Voice(sender, "udp", 53, body);
                    foreach (var client in everyone)
                    {
                        var got = Drain(client).OfType<RT_MSG_CLIENT_APP_SINGLE>().ToList();
                        Check(got.Count == (receivers.Contains(client) ? 1 : 0), $"{what}: client {client.DmeId} got {got.Count}");
                        if (got.Count == 1) Check(got[0].TargetOrSource == sender.DmeId && got[0].Payload.SequenceEqual(body[4..]) &&
                            VoiceForwardingChecks.Body(got[0]).SequenceEqual(new[] { (byte)sender.DmeId, (byte)(sender.DmeId >> 8) }.Concat(body[4..])), $"{what}: receiver form");
                    }
                }
                byte[] Ask(Server.Dme.Models.ClientObject sender, int squad, int request) => SquadRequestChecks.Request(firstSquad + squad, sender.DmeId, request);

                Reaches(alpha.client, Ask(alpha.client, 1, 0), "no table yet");
                Check(Last("Squad request refused:").Contains(" squad=none request=0(backup) reason=no_squad_table "), Last("Squad request refused:"));

                // Alpha and bravo share squad 1; charlie is in squad 2 of the same platoon; delta is on the other side.
                Table((alpha, 0, 1), (bravo, 0, 1), (charlie, 0, 2), (delta, 1, 17));
                Reaches(alpha.client, Ask(alpha.client, 1, 1), "a squad of two", bravo.client);
                Check(Last("Squad request:").Contains(" world=") && Last("Squad request:").EndsWith(" squad=1 request=1(medic) receivers=1 others=2 via=udp skipped=0"), Last("Squad request:"));
                if (voiceOn) Reaches(alpha.client, VoiceForwardingChecks.Uplink(firstSquad + 1, 1, 37), "voice in the same group", bravo.client);
                Reaches(charlie.client, Ask(charlie.client, 2, 3), "a squad of one");
                Check(Last("Squad request:").EndsWith(" squad=2 request=3(repair) receivers=0 others=3 via=udp skipped=0"), Last("Squad request:"));
                Reaches(charlie.client, Ask(charlie.client, 1, 0), "another squad's group");
                Reaches(delta.client, Ask(delta.client, 1, 0), "the other side");
                Reaches(alpha.client, Ask(bravo.client, 1, 0), "as another player");
                Check(Last("Squad request refused:").Contains($" reason=not_sender group={firstSquad + 1} size=11 sender={alpha.client.DmeId} character={bravo.client.DmeId} "), Last("Squad request refused:"));

                // A voice mute or ban stops speech only.
                var previousCache = VoiceSanctionCache.Current;
                try
                {
                    var cache = VoiceSanctionCache.Current = new VoiceSanctionCache(store);
                    Check(store.ChangeVoiceSanction("bravo", VoiceSanctionKind.Ban, false, "synthetic", "staff", null, true, Path.Combine(directory, "backups")).Applied && cache.Refresh(), "synthetic ban");
                    Reaches(bravo.client, Ask(bravo.client, 1, 2), "a voice-banned sender", alpha.client);
                }
                finally { VoiceSanctionCache.Current = previousCache; }

                // The table follows a squad change at once.
                Table((alpha, 0, 1), (bravo, 0, 2), (charlie, 0, 2), (delta, 1, 17));
                Reaches(bravo.client, Ask(bravo.client, 1, 0), "the old squad");
                Reaches(bravo.client, Ask(bravo.client, 2, 0), "the new squad", charlie.client);

                // Bursts stop at the sender's rate.
                int passed = 0;
                for (int i = 0; i < 20; i++) { host.Voice(charlie.client, "tcp", 53, Ask(charlie.client, 2, 0)); passed += Drain(bravo.client).Count; }
                Check(passed >= 3 && passed <= 4, $"{passed} of 20 requests passed");
                Check(Last("Squad request refused:").Contains(" reason=rate_limited "), Last("Squad request refused:"));

                // A player whose match ended or who left neither sends nor receives.
                var reservations = (System.Collections.IDictionary)typeof(LocalDmeHost).GetField("_reservations", HostInternals)!.GetValue(host)!;
                var ended = reservations[bravo.reservation]!;
                ended.GetType().GetField("TerminalMatchId")!.SetValue(ended, "synthetic-match");
                Reaches(bravo.client, Ask(bravo.client, 2, 0), "a sender whose match ended");
                Check(Last("Squad request refused:").Contains(" reason=not_in_match "), Last("Squad request refused:"));
                Table((alpha, 0, 1), (bravo, 0, 1), (charlie, 0, 2), (delta, 1, 17));
                Reaches(alpha.client, Ask(alpha.client, 1, 0), "a receiver whose match ended");
                Check(Last("Squad request:").Contains(" receivers=0 others=2 "), Last("Squad request:"));

                // Another message in the squad's group is counted by number and size, not relayed and not called voice.
                Reaches(alpha.client, SquadRequestChecks.Send(firstSquad + 1, 0x01, 0x23, 7, 7), "another message");
                Reaches(alpha.client, SquadRequestChecks.Send(firstSquad + 1, SquadRequestChecks.Wrap(firstSquad + 1, 0x01, 0x23, 7)), "another wrapped message");
                Reaches(alpha.client, SquadRequestChecks.Send(firstSquad + 1, 0x05, 0xDE, 0, (byte)alpha.client.DmeId, 0), "a request without its wrapper");
                const string others = "0x0123/4B=1 0x0200:0x0123/9B=1 0x05DE/5B=1";
                Check(host.OtherGroupSendCounts == others && host.VoiceCounters.Contains("malformed=0") &&
                    Last("Group sends not relayed:").EndsWith(" " + others), $"{host.OtherGroupSendCounts}; {host.VoiceCounters}");
                foreach (var prefix in new[] { "Squad request", "Group sends" })
                    Check(log.Lines(prefix).All(line => !new[] { "alpha", "bravo", "charlie", "delta" }.Any(name => line.Contains(name, StringComparison.OrdinalIgnoreCase))),
                        "a log line names a player");
                Check(bridge.Requests.All(request => request["op"]!.GetValue<string>() != "event"), "a request reached the gameplay event bridge");

                // Switched off, a request is just another message.
                SquadRequestOptions.Current = SquadRequestOptions.Off;
                await using var off = new LocalDmeHost(bridge.Client, store);
                off.Voice(alpha.client, "udp", 53, Ask(alpha.client, 1, 0));
                Check(off.OtherGroupSendCounts == "0x0200:0x05DE/11B=1", "switched off: " + off.OtherGroupSendCounts);
            }
            finally
            {
                log.Enabled = false;
                (VoiceRelayOptions.Current, SquadRequestOptions.Current, Server.Dme.Program.Plugins) = (previousVoice, previousSquad, previousPlugins);
                settings.MagApplicationId = previousApp;
            }
        }
    });
}
