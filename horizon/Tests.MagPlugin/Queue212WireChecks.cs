using RT.Models.MAG;

// Synthetic counters, flags and IEEE bit patterns; no game resources or captures.
internal static class Queue212WireChecks
{
    private static void Check(bool value, string message) {if (!value) throw new Exception(message);}
    private static void Reject(Action action)
    {try {action();} catch (ArgumentException) {return;} throw new Exception("Invalid queue profile/shape accepted");}
    private static byte[] Header(ushort type, int transaction = 7) => new byte[] {(byte)(type >> 8), (byte)type}
        .Concat(new byte[64]).Concat(new byte[] {(byte)(transaction >> 24), (byte)(transaction >> 16), (byte)(transaction >> 8), (byte)transaction}).ToArray();
    private static byte[] Words(int count, string first, string last) => Convert.FromHexString(first)
        .Concat(new byte[(count - 2) * 4]).Concat(Convert.FromHexString(last)).ToArray();
    private static void Ends(uint[] values, uint first, uint last) {values[0] = first; values[^1] = last;}
    private static MagMessage RoundTrip(MagMessage message, byte[] expected)
    {
        var wire = MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
        Check(wire.SequenceEqual(expected), "Wrong 1793 queue/status bytes: " + message.GetType().Name);
        Check(MagMessageCodec.TryParseForProtocol(expected, 20231, 1793, out var parsed) && parsed.GetType() == message.GetType(), "Queue type lost");
        Check(MagMessageCodec.SerializeForProtocol(parsed, 20231, 1793).SequenceEqual(expected), "Queue raw fields lost");
        Check(!MagMessageCodec.TryParseClientForProtocol(expected, 20231, 1793, out _), "Offline queue entered runtime dispatch");
        return parsed;
    }

    public static void Requests()
    {
        var request = new MagJoinGame212Request {TransactionId = 7, Kind = 1, Value0 = 0x40, Value1 = 0x89abcdef, ClientType = 7, PartyId = 0x10203040};
        byte[] expected = Header(0x0012).Concat(Convert.FromHexString("010000004089abcdef0710203040")).ToArray();
        request.RsaWords[0] = 0x01020304; Convert.FromHexString("01020304").CopyTo(expected, 2);
        var parsed = (MagJoinGame212Request)RoundTrip(request, expected);
        Check(parsed.Kind == 1 && parsed.Value0 == 0x40 && parsed.Value1 == 0x89abcdef && parsed.ClientType == 7 && parsed.PartyId == 0x10203040,
            "Join request kind/mask/raw values changed");
        Check(parsed.RsaWords[0] == 0x01020304 && parsed.TransactionId == 7, "Common queue header changed");
        RoundTrip(new MagCancelJoin212Request {TransactionId = 7, PartyId = 0x12345678}, Header(0x0015).Concat(Convert.FromHexString("12345678")).ToArray());
        RoundTrip(new MagServerStatus212Request {TransactionId = 7}, Header(0x0263));

        var response = new MagJoinGame212Response {TransactionId = 7, Result = -128, MediusWorldUid = 0x11223344,
            ConnectionType = 0x0102, AddressType = 0x0304, ServerAddress = Enumerable.Range(0,16).Select(i => (byte)i).ToArray(),
            ServerPort = 0x5566, WorldId = 0x778899aa, AccessKey = Enumerable.Range(0x80,17).Select(i => (byte)i).ToArray(), Piuid = 0xbbccddee};
        var body = Convert.FromHexString("801122334401020304000102030405060708090a0b0c0d0e0f5566778899aa808182838485868788898a8b8c8d8e8f90bbccddee");
        var answer = (MagJoinGame212Response)RoundTrip(response, Header(0x0013).Concat(body).ToArray());
        Check(answer.Result == -128 && answer.ServerPort == 0x5566 && answer.AccessKey.SequenceEqual(response.AccessKey), "Join response raw fields changed");
    }

    private static (MagJoinGame212Update Message, byte[] Wire) Update()
    {
        var update = new MagJoinGame212Update {TransactionId = 7, Success = true, QueuedType = -2};
        Ends(update.QueueSizes, 0x01234567, 0x89abcdef);
        // Independent bit-string oracle: bool1, signed8 and18u32;585bodybits.
        var body = Convert.FromHexString("ff0091a2b38000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000044d5e6f780");
        return (update, Header(0x0014).Concat(body).ToArray());
    }
    private static (MagJoinGame212Confirm Message, byte[] Wire) Confirm() => (
        new MagJoinGame212Confirm {TransactionId = 0x01020304, Mask = 0x89abcdef, Result = -2, Flag = true, Value = 0x11223344},
        Convert.FromHexString("003b0102030489abcdeffe889119a200"));
    public static void UpdatesAndConfirm()
    {
        var update = Update(); var decoded = (MagJoinGame212Update)RoundTrip(update.Message, update.Wire);
        Check(update.Wire.Length == 144 && decoded.Success && decoded.QueuedType == -2 && decoded.QueueSizes.Length == 18 &&
            decoded.QueueSizes[0] == 0x01234567 && decoded.QueueSizes[17] == 0x89abcdef, "Join update used the old12 counters");
        var confirm = Confirm(); var parsed = (MagJoinGame212Confirm)RoundTrip(confirm.Message, confirm.Wire);
        Check(confirm.Wire.Length == 16 && parsed.TransactionId == 0x01020304 && parsed.Mask == 0x89abcdef && parsed.Result == -2 && parsed.Flag &&
            parsed.Value == 0x11223344, "Confirm used a common RSA header or lost unaligned fields");
    }

    private static (MagServerStatus212Response Message, byte[] Wire) Status()
    {
        var status = new MagServerStatus212Response {TransactionId = 7};
        Ends(status.Counters0, 0x01020304, 0xaabbccdd); Ends(status.Counters1, 0x11223344, 0x89abcdef);
        status.ContractValues[0] = -128; status.ContractValues[14] = -1;
        Ends(status.Counters2, 0x55667788, 0xff000001); Ends(status.Values174, 0x12345678, 0x7fffffff);
        Ends(status.Values18c, 0x9abcdef0, 0x80000000);
        ushort[] values = {0x1357,0x2468,0,0xffff,0x8000,1};
        bool[][] flags = {new[] {true,false,true,false}, new[] {false,true,false,true}, new[] {true,true,true,true},
            new[] {false,false,false,false}, new[] {true,false,false,true}, new[] {false,true,true,false}};
        for (int i = 0; i < 6; i++) status.QueueControls[i] = new MagQueueControl212 {Value = values[i], Flags = flags[i]};
        status.ControlFlags = new[] {true,false,true};
        Ends(status.Tail.Words0, 0x01020304, 0xaabbccdd); status.Tail.Flags = new[] {true,false};
        status.Tail.FloatBits = new uint[] {0x80000000, 0x7fc12345}; // Negative zero and a specific NaN payload.
        Ends(status.Tail.Words1, 0x11223344, 0x89abcdef); status.Tail.Value = 0x55667788;
        var enums = new byte[15]; enums[0] = 0x80; enums[14] = 0xff;
        // The prefix is byte aligned. Controls are120bits; the final453bits are unaligned.
        var body = Words(18,"01020304","aabbccdd").Concat(Words(18,"11223344","89abcdef")).Concat(enums)
            .Concat(Words(18,"55667788","ff000001")).Concat(Words(6,"12345678","7fffffff"))
            .Concat(Words(6,"9abcdef0","80000000")).Concat(Convert.FromHexString("1357a246850000fffff08000900016"))
            .Concat(Convert.FromHexString("a02040608000000000000000000000001557799bb400000003fe091a2889119a20000000000000000000000000000000044d5e6f7aab33bc40")).ToArray();
        return (status, Header(0x0264).Concat(body).ToArray());
    }
    public static void StatusLayout()
    {
        var status = Status(); var decoded = (MagServerStatus212Response)RoundTrip(status.Message, status.Wire);
        Check(status.Wire.Length == 421 && decoded.Counters0[17] == 0xaabbccdd && decoded.Counters1[0] == 0x11223344 &&
            decoded.ContractValues[0] == -128 && decoded.ContractValues[14] == -1 && decoded.Counters2[17] == 0xff000001 &&
            decoded.Values174[5] == 0x7fffffff && decoded.Values18c[5] == 0x80000000, "Status array sizes/order changed");
        Check(decoded.QueueControls[0].Value == 0x1357 && decoded.QueueControls[5].Flags.SequenceEqual(new[] {false,true,true,false}) &&
            decoded.ControlFlags.SequenceEqual(new[] {true,false,true}), "Status controls lost bit alignment");
        Check(decoded.Tail.FloatBits.SequenceEqual(new uint[] {0x80000000,0x7fc12345}) && decoded.Tail.Words0[4] == 0xaabbccdd &&
            decoded.Tail.Words1[5] == 0x89abcdef && decoded.Tail.Value == 0x55667788, "Status tail/IEEE payload bits changed");
    }

    public static void Boundaries()
    {
        var fixtures = new List<(MagMessage Message, byte[] Wire)> {Update(), Confirm(), Status(),
            (new MagJoinGame212Request {TransactionId = 7}, Header(0x0012).Concat(new byte[14]).ToArray()),
            (new MagJoinGame212Response {TransactionId = 7}, Header(0x0013).Concat(new byte[52]).ToArray()),
            (new MagServerStatus212Request {TransactionId = 7}, Header(0x0263)),
            (new MagCancelJoin212Request {TransactionId = 7}, Header(0x0015).Concat(new byte[4]).ToArray())};
        foreach (var (message, wire) in fixtures)
        {
            for (int end = 0; end < wire.Length; end++)
                Check(!MagMessageCodec.TryParseForProtocol(wire[..end], 20231, 1793, out _), "Truncated queue field accepted");
            Check(!MagMessageCodec.TryParseForProtocol(wire.Concat(new byte[] {0}).ToArray(), 20231, 1793, out _), "Trailing queue byte accepted");
            Reject(() => MagMessageCodec.SerializeForProtocol(message, 20231, 1740));
            Reject(() => MagMessageCodec.SerializeForApplication(message, 20231));
            Reject(() => MagMessageCodec.Serialize(message));
            Check(!MagMessageCodec.TryParseForProtocol(wire, 20230, 1793, out _), "Queue used wrong app");
            Check(!MagMessageCodec.TryParseForProtocol(wire, 20231, 1794, out _), "Queue guessed unknown profile");
        }
        foreach (var wire in new[] {Update().Wire, Confirm().Wire, Status().Wire})
        {var bad = (byte[])wire.Clone(); bad[^1] |= 1; Check(!MagMessageCodec.TryParseForProtocol(bad, 20231, 1793, out _), "Nonzero queue padding accepted");}
        foreach (var message in new MagMessage[] {new MagRetailJoinGameRequest(),new MagRetailJoinGameResponse(),new MagRetailJoinGameUpdate(),
            new MagRetailCancelJoinRequest(),new MagServerStatusRequest(),new MagServerStatusResponse()})
            Reject(() => MagMessageCodec.SerializeForProtocol(message, 20231, 1793));
        var legacy = MagMessageCodec.SerializeForProtocol(new MagServerStatusRequest(), 20231, 1740);
        Check(legacy.Length == 70 && legacy[0] == 0x02 && legacy[1] == 0x4b &&
            MagMessageCodec.TryParseClientForProtocol(legacy, 20231, 1740, out var old) && old is MagServerStatusRequest, "Legacy status changed");
        foreach (Action<MagServerStatus212Response> change in new Action<MagServerStatus212Response>[] {
            s=>s.Counters0=new uint[17], s=>s.Counters1=null, s=>s.ContractValues=new sbyte[14], s=>s.Counters2=new uint[19],
            s=>s.Values174=new uint[5], s=>s.Values18c=new uint[7], s=>s.QueueControls=new MagQueueControl212[5],
            s=>s.QueueControls[0]=null, s=>s.QueueControls[0].Flags=new bool[3], s=>s.ControlFlags=new bool[2],
            s=>s.Tail=null, s=>s.Tail.Words0=new uint[4], s=>s.Tail.Flags=new bool[3], s=>s.Tail.FloatBits=new uint[1], s=>s.Tail.Words1=new uint[5]})
        {var s=Status().Message; change(s); Reject(()=>MagMessageCodec.SerializeForProtocol(s,20231,1793));}
        Reject(()=>MagMessageCodec.SerializeForProtocol(new MagJoinGame212Response {ServerAddress=new byte[15]},20231,1793));
        Reject(()=>MagMessageCodec.SerializeForProtocol(new MagJoinGame212Response {AccessKey=new byte[16]},20231,1793));
        Reject(()=>MagMessageCodec.SerializeForProtocol(new MagJoinGame212Update {QueueSizes=new uint[12]},20231,1793));
        Reject(()=>MagMessageCodec.SerializeForProtocol(new MagServerStatus212Request {RsaWords=new uint[15]},20231,1793));
    }
}
