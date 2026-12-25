using System.Text;
using RT.Models;
using RT.Models.MAG;
using Server.Medius;

// Synthetic 2.12 DLC join guard checks: product lists, identity tails and joins are invented here.
internal static class Dlc212JoinGuardChecks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    // A synthetic identity tail: a recognisable OpenPSID and an SceNpId with an invented online ID.
    private static readonly byte[] Tail = Enumerable.Repeat((byte)0xa5, 16)
        .Concat(Encoding.ASCII.GetBytes("zq-online-npid1")).Concat(Enumerable.Repeat((byte)0xc3, 21)).ToArray();

    // The wire written out by hand, not by the codec: one MSB-first bit string with a one-bit flag.
    private static string Bits(uint value, int count) => Convert.ToString(value, 2).PadLeft(count, '0');
    private static byte[] Pack(string bits)
    {
        bits = bits.PadRight((bits.Length + 7) / 8 * 8, '0');
        return Enumerable.Range(0, bits.Length / 8).Select(i => Convert.ToByte(bits.Substring(8 * i, 8), 2)).ToArray();
    }
    private static byte[] HandWritten(int[] owned, bool flag, int[] title, byte[] tail) => Pack(
        Bits(0x0257, 16) + Bits((uint)owned.Length, 16) + string.Concat(owned.Select(v => Bits((uint)v, 32))) + (flag ? "1" : "0") +
        Bits((uint)title.Length, 16) + string.Concat(title.Select(v => Bits((uint)v, 32))) + string.Concat(tail.Select(v => Bits(v, 8))));

    // The tail as it sits in the message: one bit off the byte boundary.
    private static readonly byte[] ShiftedTail = Pack("0" + string.Concat(Tail.Select(v => Bits(v, 8))));

    private static readonly string[] TailForms =
    {
        Convert.ToHexString(ShiftedTail, 1, 4), Convert.ToHexString(ShiftedTail, 1, 4).ToLowerInvariant(),
        Convert.ToHexString(ShiftedTail, 17, 6), Convert.ToHexString(ShiftedTail, 17, 6).ToLowerInvariant(),
        Convert.ToHexString(ShiftedTail, 40, 4), Convert.ToHexString(ShiftedTail, 40, 4).ToLowerInvariant(),
        "a5a5", "A5A5", "c3c3", "C3C3", "zq-online-npid1", "zq-online",
        Convert.ToHexString(Encoding.ASCII.GetBytes("zq-online")), Convert.ToHexString(Encoding.ASCII.GetBytes("zq-online")).ToLowerInvariant(),
        Convert.ToBase64String(Tail.Take(16).ToArray())
    };

    private static void NoIdentity(string text, string where)
    {
        if (text == null) return;
        foreach (string form in TailForms)
            Check(!text.Contains(form), $"{where} carries identity bytes ({form}): {text}");
    }

    private static MagRetailJoinGameRequest Join(uint mask, byte kind = 1, int transaction = 0x21) =>
        Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = transaction, Kind = kind, Value0 = mask });

    /// <summary>0x0257 parses into the owned indices, and a failure names a stage, never the tail.</summary>
    public static void Parse()
    {
        Check(Tail.Length == MagUnlocks212Codec.IdentityTailBytes, "Synthetic tail shape");
        byte[] message = MagUnlocks212Codec.Serialize(new[] { 0, 2, 3, 4 }, true, new[] { 4 }, Tail);
        Check(message.SequenceEqual(HandWritten(new[] { 0, 2, 3, 4 }, true, new[] { 4 }, Tail)), "Unlocks wire form");
        Check(MagUnlocks212Codec.TryParse(message, out var lists, out string failure) && failure == null &&
            lists.Owned.SequenceEqual(new[] { 0, 2, 3, 4 }) && lists.Flag && lists.Title.SequenceEqual(new[] { 4 }), "Unlocks lists not read");
        // Every shape, either flag: 59 bytes plus four per index.
        foreach (int[] owned in new[] { Array.Empty<int>(), new[] { 2 }, new[] { 1, 2, 3, 4 }, new[] { 0, 2, 3, 4 }, new[] { 0, 1, 2, 3, 4 } })
            foreach (int[] title in new[] { Array.Empty<int>(), new[] { 0 }, new[] { 0, 1 } })
                foreach (bool flag in new[] { false, true })
                {
                    byte[] wire = HandWritten(owned, flag, title, Tail);
                    Check(wire.Length == 59 + 4 * (owned.Length + title.Length) && MagUnlocks212Codec.TryParse(wire, out var shape) &&
                        shape.Owned.SequenceEqual(owned) && shape.Title.SequenceEqual(title) && shape.Flag == flag,
                        $"Unlocks shape {owned.Length}/{flag}/{title.Length} not read");
                }
        // The byte the last list bits share with the OpenPSID is given out with the OpenPSID's bits cleared.
        byte[] shared = HandWritten(new[] { 0, 1, 2, 3, 4 }, true, Array.Empty<int>(), Enumerable.Repeat((byte)0xff, 52).ToArray());
        Check(shared.Length == 79 && shared[24] == 0x80 && shared[25] == 0 && shared[26] == 0x7f && MagUnlocks212Codec.TryParse(shared, out var sharedLists) &&
            Convert.ToHexString(sharedLists.ToPrefix(), 24, 3) == "800000" && sharedLists.ToPrefix().Length == 27, "Shared byte not cleared");
        // A message with a byte-wide flag has the same size. With the flag set it does not parse (fail open);
        // with it clear the bits are the same and so are the lists.
        byte[] ByteFlag(byte flag) => Convert.FromHexString("02570005" + "0000000000000001000000020000000300000004" + flag.ToString("x2") + "0000").Concat(Tail).ToArray();
        Check(ByteFlag(1).Length == 79 && !MagUnlocks212Codec.TryParse(ByteFlag(1), out _, out string byteFlag) &&
            byteFlag == "title-count-over-bound/owned-count=5", "Byte-wide flag parsed");
        Check(MagUnlocks212Codec.TryParse(ByteFlag(0), out var clearFlag) && !clearFlag.Flag && clearFlag.Title.Length == 0 &&
            clearFlag.Owned.SequenceEqual(new[] { 0, 1, 2, 3, 4 }), "Clear byte-wide flag changed the lists");
        // The pre-licence client's message (all five products, no title list) is 79 bytes.
        byte[] all = MagUnlocks212Codec.Serialize(new[] { 0, 1, 2, 3, 4 }, false, Array.Empty<int>(), Tail);
        Check(all.Length == 79 && MagUnlocks212Codec.TryParse(all, out var allLists) && allLists.Owned.SequenceEqual(new[] { 0, 1, 2, 3, 4 }),
            "79-byte unlocks not read");

        // Failures: a fixed stage name plus the u16 right after the type, and only when the tail is past it.
        void Fails(byte[] payload, string expected)
        {
            Check(!MagUnlocks212Codec.TryParse(payload, out var none, out string reason) && none == null && reason == expected,
                $"Expected failure {expected}, got {reason}");
            NoIdentity(reason, "Parse failure");
        }
        Fails(all[..78], "tail-not-52/owned-count=5");
        Fails(all.Append((byte)0).ToArray(), "tail-not-52/owned-count=5");
        Fails(all[..3], "owned-count-past-end");
        Fails(all[..20], "owned-list-past-end");
        Fails(all[..24], "flag-past-end");
        byte[] littleEndian = (byte[])all.Clone(); littleEndian[2] = 0x05; littleEndian[3] = 0x00;
        Fails(littleEndian, "owned-count-over-bound/owned-count=1280");
        byte[] bigTitle = (byte[])all.Clone(); bigTitle[25] = 0xff;
        Fails(bigTitle, "title-count-over-bound/owned-count=5");
        byte[] longTitle = (byte[])all.Clone(); longTitle[25] = 0x0a; // 20 title indices: more than the rest holds.
        Fails(longTitle, "title-list-past-end/owned-count=5");
        Check(!MagUnlocks212Codec.TryParse(new byte[] { 0x02, 0x58, 0, 0 }, out _, out string other) && other == "not-unlocks", "Other type parsed");
    }

    /// <summary>The MLS session keeps only the owned indices; the redacted log forms carry no identity byte.</summary>
    public static void Session() => Mls212PostLoginChecks.WithProfile(20231, 1793, () =>
    {
        var now = DateTime.UtcNow;
        var registry = new MagLoginRegistry();
        var mls = Mls212PostLoginChecks.Ready(registry, "synthetic212", "synthetic-212-dlc", now);
        IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Send(byte[] payload, byte plugin = 1) => mls.HandleMany(Mls212PostLoginChecks.Envelope(payload, plugin), now);
        byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
        byte[] noEscalation = MagUnlocks212Codec.Serialize(new[] { 0, 2, 3, 4 }, true, Array.Empty<int>(), Tail);

        // Before Ready the message is refused and nothing is kept.
        Check(Send(noEscalation).Count == 0 && mls.LastRefusal == "unlocks-before-ready" &&
            mls.Unlocks212 == MagMlsSession.Unlocks212State.None && mls.OwnedProducts212 == null, "Unlocks kept before Ready");
        NoIdentity(mls.LastRefusal, "Refusal");
        Send(Wire(new MagHello()), 0);
        Send(Wire(new MagProtocolInfo { ProtocolVersion = 1793 }));
        Check(mls.State == MagMlsSession.SessionState.Ready, "1793 MLS not ready");

        Check(Send(noEscalation).Count == 0 && mls.LastRefusal == null && mls.Unlocks212 == MagMlsSession.Unlocks212State.Read &&
            mls.OwnedProducts212.OrderBy(v => v).SequenceEqual(new[] { 0, 2, 3, 4 }), "Owned products not kept");
        Check(mls.StorageStatus == "unlocks-received-no-reply/owned=4/title=0/all-products-owned", "Unlocks status: " + mls.StorageStatus);
        Check(mls.PayloadHead(noEscalation) == "redacted(identity)", "Unlocks head not redacted");
        NoIdentity(mls.StorageStatus, "Storage status");
        // The session keeps no copy of the message: no property holds the tail.
        foreach (var property in typeof(MagMlsSession).GetProperties())
        {
            if (property.GetIndexParameters().Length != 0) continue;
            object value = property.GetValue(mls);
            if (value is byte[] bytes)
                Check(!Convert.ToHexString(bytes).Contains(Convert.ToHexString(Tail.Take(16).ToArray())), $"{property.Name} holds the OpenPSID");
            NoIdentity(value?.ToString(), property.Name);
        }
        Check(MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Refuse, "Escalation admitted without its pack");
        Check(MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x08)).Outcome == MagV212DlcJoinGuard.Outcome.Owned, "Interdiction refused with its pack");

        // An unreadable message leaves no owned set behind (fail open) and is logged by stage only.
        Check(Send(noEscalation[..60]).Count == 0 && mls.Unlocks212 == MagMlsSession.Unlocks212State.Unreadable && mls.OwnedProducts212 == null &&
            mls.StorageStatus == "unlocks-unreadable-no-reply/bytes=60/reason=tail-not-52/owned-count=4/all-products-owned",
            "Unreadable unlocks status: " + mls.StorageStatus);
        NoIdentity(mls.StorageStatus, "Unreadable status");
        Check(MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Outcome == MagV212DlcJoinGuard.Outcome.AllowedUnreadableUnlocks, "Unreadable unlocks refused");
        // A later readable message replaces it.
        Send(MagUnlocks212Codec.Serialize(new[] { 0, 1, 2, 3, 4 }, false, Array.Empty<int>(), Tail));
        Check(mls.Unlocks212 == MagMlsSession.Unlocks212State.Read && mls.OwnedProducts212.Count == 5 &&
            MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Outcome == MagV212DlcJoinGuard.Outcome.Owned, "Escalation refused with its pack");
        // The same without Interdiction, and an empty list, which names no missing pack.
        Send(HandWritten(new[] { 1, 2, 3, 4 }, true, Array.Empty<int>(), Tail));
        Check(MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x08)).Refuse &&
            MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Outcome == MagV212DlcJoinGuard.Outcome.Owned, "Interdiction pack not enforced");
        // Neither pack: three products, 71 bytes, and both modes refused whatever the flag says.
        foreach (bool flag in new[] { false, true })
        {
            byte[] noPacks = HandWritten(new[] { 2, 3, 4 }, flag, Array.Empty<int>(), Tail);
            Send(noPacks);
            Check(noPacks.Length == 71 && MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Refuse &&
                MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x08)).Refuse, "No packs admitted");
        }
        Send(HandWritten(Array.Empty<int>(), true, Array.Empty<int>(), Tail));
        Check(mls.Unlocks212 == MagMlsSession.Unlocks212State.Read &&
            MagV212DlcJoinGuard.Evaluate(true, mls, Join(0x02)).Outcome == MagV212DlcJoinGuard.Outcome.AllowedEmptyUnlocks, "Empty owned list refused");

        // Nothing kept or written depends on the identity: other identities give the same status, log head,
        // owned set and capture line, whether or not the message can be read.
        string Trace(byte[] tail, int drop)
        {
            byte[] wire = HandWritten(new[] { 0, 2, 3, 4 }, true, Array.Empty<int>(), tail);
            wire = wire[..^drop];
            Send(wire);
            return string.Join("|", mls.StorageStatus, mls.PayloadHead(wire), mls.Unlocks212, mls.OwnedProducts212 == null ? "-" : string.Join(",", mls.OwnedProducts212),
                MagPayloadCapture.Line("mls", "c1", wire, "Ready", 0, new DateTime(2030, 1, 1, 0, 0, 0, DateTimeKind.Utc)));
        }
        foreach (int drop in new[] { 0, 1, 20 })
            foreach (byte fill in new byte[] { 0x00, 0x01, 0x80, 0xff })
                Check(Trace(Tail, drop) == Trace(Enumerable.Repeat(fill, 52).ToArray(), drop), $"Identity bytes change what is kept (drop {drop}, fill {fill})");
        registry.Release("synthetic-212-dlc");

        // The payload capture keeps the lists and never the tail.
        string line = MagPayloadCapture.Line("mls", "c1", noEscalation, "Ready", 0, new DateTime(2030, 1, 1, 0, 0, 0, DateTimeKind.Utc));
        NoIdentity(line, "Capture line");
        Check(line.Contains("\"tail_redacted\":52"), "Capture line not redacted: " + line);
        NoIdentity(MagPayloadCapture.Line("mls", "c1", noEscalation[..60], "Ready", 0, DateTime.UtcNow), "Unreadable capture line");
        return 0;
    });

    /// <summary>Owned packs allow, missing packs refuse with join result 8, no 0x0257 allows, 1740 is untouched.</summary>
    public static void Joins()
    {
        var all = new HashSet<int> { 0, 1, 2, 3, 4 };
        var noEscalation = new HashSet<int> { 0, 2, 3, 4 };
        var noInterdiction = new HashSet<int> { 1, 2, 3, 4 };
        var read = MagMlsSession.Unlocks212State.Read;
        MagV212DlcJoinGuard.Outcome Outcome(uint mask, IReadOnlySet<int> owned, MagMlsSession.Unlocks212State state = MagMlsSession.Unlocks212State.Read,
            bool enabled = true, uint protocol = 1793, byte kind = 1) =>
            MagV212DlcJoinGuard.Evaluate(enabled, protocol, Join(mask, kind), state, owned).Outcome;

        // Escalation is 2.12 mask 0x02 (lobby type 4), product 1; Interdiction is mask 0x08 (lobby type 5), product 0.
        Check(Outcome(0x02, all) == MagV212DlcJoinGuard.Outcome.Owned && Outcome(0x08, all) == MagV212DlcJoinGuard.Outcome.Owned, "Owned packs refused");
        Check(Outcome(0x02, noEscalation) == MagV212DlcJoinGuard.Outcome.Refused && Outcome(0x08, noEscalation) == MagV212DlcJoinGuard.Outcome.Owned,
            "Escalation pack not enforced");
        Check(Outcome(0x08, noInterdiction) == MagV212DlcJoinGuard.Outcome.Refused && Outcome(0x02, noInterdiction) == MagV212DlcJoinGuard.Outcome.Owned,
            "Interdiction pack not enforced");
        Check(Outcome(0x02, new HashSet<int> { 2 }) == MagV212DlcJoinGuard.Outcome.Refused && Outcome(0x08, new HashSet<int> { 2 }) == MagV212DlcJoinGuard.Outcome.Refused,
            "A list with neither pack admitted an add-on mode");
        // An empty list is a client whose product table was not loaded, not one without packs.
        Check(Outcome(0x02, new HashSet<int>()) == MagV212DlcJoinGuard.Outcome.AllowedEmptyUnlocks &&
            Outcome(0x08, new HashSet<int>()) == MagV212DlcJoinGuard.Outcome.AllowedEmptyUnlocks, "Empty owned list refused");
        // Base modes are never guarded, whatever the list says.
        foreach (uint mask in new[] { 0x01u, 0x04u, 0x10u, 0x20u, 0x40u, 0x0au, 0u })
            Check(Outcome(mask, new HashSet<int>()) == MagV212DlcJoinGuard.Outcome.NotGuarded, $"Mask 0x{mask:x} guarded");
        // A join by location carries no mode mask.
        Check(Outcome(4, new HashSet<int>(), kind: 2) == MagV212DlcJoinGuard.Outcome.NotGuarded, "Kind 2 join guarded");
        // No 0x0257 (or an unreadable one): fail open.
        Check(Outcome(0x02, null, MagMlsSession.Unlocks212State.None) == MagV212DlcJoinGuard.Outcome.AllowedNoUnlocks &&
            Outcome(0x08, null, MagMlsSession.Unlocks212State.Unreadable) == MagV212DlcJoinGuard.Outcome.AllowedUnreadableUnlocks, "Missing unlocks refused");
        // Off, and every 1740 join: untouched.
        Check(Outcome(0x02, noEscalation, enabled: false) == MagV212DlcJoinGuard.Outcome.NotGuarded, "Disabled guard refused");
        Check(Outcome(0x02, noEscalation, protocol: 1740) == MagV212DlcJoinGuard.Outcome.NotGuarded, "1740 join guarded");
        foreach (var v1 in new MagJoinGameRequest[]
            {
                new MagRetailJoinGameRequest { Preference = 1, Value = 4 }, new MagRetailJoinGameRequest { Preference = 1, Value = 5 },
                new MagJoinGameRequest { Preference = 1, Value = 4 }
            })
        {
            Check(MagV212DlcJoinGuard.Evaluate(true, 1740, v1, MagMlsSession.Unlocks212State.Read, new HashSet<int>()).Outcome == MagV212DlcJoinGuard.Outcome.NotGuarded,
                "A 1740 join was guarded");
        }
        Check(MagV212DlcJoinGuard.Evaluate(true, 1793, new MagJoinGameRequest { Preference = 1, Value = 4 }, read, new HashSet<int>()).Outcome ==
            MagV212DlcJoinGuard.Outcome.NotGuarded, "A prototype join was guarded");
        Mls212PostLoginChecks.WithProfile(20231, 1740, () =>
        {
            // A 1740 session never reads 0x0257 and is never guarded.
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var mls = Mls212PostLoginChecks.Ready(registry, "synthetic212", "synthetic-1740-dlc", now);
            mls.HandleMany(Mls212PostLoginChecks.Envelope(MagMessageCodec.SerializeForApplication(new MagHello(), 20231), 0), now);
            mls.HandleMany(Mls212PostLoginChecks.Envelope(MagMessageCodec.SerializeForApplication(new MagProtocolInfo { ProtocolVersion = 1740 }, 20231), 1), now);
            mls.HandleMany(Mls212PostLoginChecks.Envelope(MagUnlocks212Codec.Serialize(new[] { 0 }, false, Array.Empty<int>(), Tail), 1), now);
            Check(mls.Unlocks212 == MagMlsSession.Unlocks212State.None && mls.OwnedProducts212 == null, "1740 session read 0x0257");
            Check(MagV212DlcJoinGuard.Evaluate(true, mls, new MagRetailJoinGameRequest { Preference = 1, Value = 4 }).Outcome ==
                MagV212DlcJoinGuard.Outcome.NotGuarded, "1740 session guarded");
            registry.Release("synthetic-1740-dlc");
            return 0;
        });

        // The refusal is 0x0013 with join result 8 and the request's transaction, and no endpoint.
        byte[] refusal = MagMessageCodec.SerializeForProtocol(Mag212LobbyTranslation.ToWire(MagV212DlcJoinGuard.Refusal(0x21)), 20231, 1793);
        Check(refusal[0] == 0x00 && refusal[1] == 0x13 && MagMessageCodec.TryParseForProtocol(refusal, 20231, 1793, out var parsed) &&
            parsed is MagJoinGame212Response { TransactionId: 0x21, Result: 8, ServerPort: 0, WorldId: 0 } response &&
            response.ServerAddress.All(b => b == 0) && response.AccessKey.All(b => b == 0), "Refusal is not 0x0013 result 8");

        // One line per guarded decision: mode and reason, the owned indices, and no identity.
        var refused = MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x02), read, noEscalation);
        Check(MagV212DlcJoinGuard.LogLine(refused, noEscalation) ==
            "MAG 2.12 DLC join refused: mode=Escalation reason=pack-not-owned product=1 owned=0,2,3,4 result=8", "Refusal line");
        Check(MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x08), read, noInterdiction), noInterdiction) ==
            "MAG 2.12 DLC join refused: mode=Interdiction reason=pack-not-owned product=0 owned=1,2,3,4 result=8", "Interdiction refusal line");
        Check(MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x02), read, new HashSet<int>()), new HashSet<int>()) ==
            "MAG 2.12 DLC join allowed: mode=Escalation reason=owned-list-empty (fail open)", "Empty-list fail-open line");
        Check(MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x02), MagMlsSession.Unlocks212State.None, null), null) ==
            "MAG 2.12 DLC join allowed: mode=Escalation reason=no-unlocks-received (fail open)", "Fail-open line");
        Check(MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x08), MagMlsSession.Unlocks212State.Unreadable, null), null) ==
            "MAG 2.12 DLC join allowed: mode=Interdiction reason=unlocks-unreadable (fail open)", "Unreadable fail-open line");
        Check(MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x02), read, all), all) == null &&
            MagV212DlcJoinGuard.LogLine(MagV212DlcJoinGuard.Evaluate(true, 1793, Join(0x01), read, all), all) == null, "Unguarded joins logged");
    }

    /// <summary>MAG_V212_DLC_JOIN_GUARD: on unless 0; other values refuse to start.</summary>
    public static void Switch()
    {
        bool Enabled(string value) => MagV212DlcJoinGuard.EnabledFromEnvironment(name => name == MagV212DlcJoinGuard.Variable ? value : null);
        Check(Enabled(null) && Enabled("") && Enabled("1") && Enabled(" 1 ") && !Enabled("0") && !Enabled(" 0"), "Switch values");
        foreach (string bad in new[] { "yes", "off", "2", "true" })
        {
            try { Enabled(bad); throw new Exception($"Switch accepted {bad}"); }
            catch (InvalidDataException) { }
        }
    }
}
