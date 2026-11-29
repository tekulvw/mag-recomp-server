using System.Buffers.Binary;
using System.Text;
using RT.Models.MAG;
using Server.Medius;

// Distinct invented field values so every offset is checked; no captures or game data.
internal static class LoginReply212Checks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    private static byte[] Pattern(int length, byte start)
    { var bytes = new byte[length]; for (int i = 0; i < length; i++) bytes[i] = (byte)(start + i); return bytes; }

    // 0x0031: wire ID, sixteen RSA words, transaction, then the byte-aligned MSB-first login descriptor.
    public static void ReplyOffsets()
    {
        var reply = new MagRetailAccountLoginResponse {
            TransactionId = 0x0a0b0c0d, LobbyWorldUid = 0x11121314, AccountId = 0x21222324, ConnectionType = 0x3132, AddressType = 0x4142,
            ServerAddress = Pattern(16, 0x50), ServerPort = 0x6162, WorldId = 0x71727374, AccessKey = Pattern(17, 0x80), SessionKey = Pattern(17, 0xa0),
            Result = 0xc1, Piuid = 0xd1d2d3d4, QueuePosition = 0xe1e2e3e4, QueueTimeLeft = 0xf1f2f3f4, TimestampWord0 = 0x01020304, TimestampWord1 = 0x05060708 };
        byte[] wire = MagMessageCodec.SerializeForProtocol(reply, 20231, 1793);
        uint U32(int offset) => BinaryPrimitives.ReadUInt32BigEndian(wire.AsSpan(offset));
        ushort U16(int offset) => BinaryPrimitives.ReadUInt16BigEndian(wire.AsSpan(offset));
        Check(wire.Length == 159, "1793 login reply length changed: " + wire.Length);
        Check(U16(0) == 0x0031, "1793 login reply wire ID is not 0x0031");
        Check(wire.Skip(2).Take(64).All(b => b == 0), "Login reply RSA words not zero");
        Check(U32(66) == 0x0a0b0c0d, "Transaction offset");
        Check(U32(70) == 0x11121314, "LobbyWorldUid offset");
        Check(U32(74) == 0x21222324, "AccountId offset");
        Check(U16(78) == 0x3132 && U16(80) == 0x4142, "Connection/address type offsets");
        Check(wire.AsSpan(82, 16).SequenceEqual(Pattern(16, 0x50)), "Server address offset");
        Check(U16(98) == 0x6162, "Server port offset");
        Check(U32(100) == 0x71727374, "WorldId offset");
        Check(wire.AsSpan(104, 17).SequenceEqual(Pattern(17, 0x80)), "Access key offset");
        Check(wire.AsSpan(121, 17).SequenceEqual(Pattern(17, 0xa0)), "Session key offset");
        Check(wire[138] == 0xc1, "Result offset");
        Check(U32(139) == 0xd1d2d3d4 && U32(143) == 0xe1e2e3e4 && U32(147) == 0xf1f2f3f4, "Piuid/queue offsets");
        Check(U32(151) == 0x01020304 && U32(155) == 0x05060708, "Timestamp offsets");

        Check(MagMessageCodec.TryParseForProtocol(wire, 20231, 1793, out var parsed) && parsed is MagRetailAccountLoginResponse back &&
            back.TransactionId == reply.TransactionId && back.LobbyWorldUid == reply.LobbyWorldUid && back.AccountId == reply.AccountId &&
            back.ConnectionType == reply.ConnectionType && back.AddressType == reply.AddressType && back.ServerAddress.SequenceEqual(reply.ServerAddress) &&
            back.ServerPort == reply.ServerPort && back.WorldId == reply.WorldId && back.AccessKey.SequenceEqual(reply.AccessKey) &&
            back.SessionKey.SequenceEqual(reply.SessionKey) && back.Result == reply.Result && back.Piuid == reply.Piuid &&
            back.QueuePosition == reply.QueuePosition && back.QueueTimeLeft == reply.QueueTimeLeft &&
            back.TimestampWord0 == reply.TimestampWord0 && back.TimestampWord1 == reply.TimestampWord1, "1793 login reply did not round-trip");
        for (int end = 2; end < wire.Length; end++)
            Check(!MagMessageCodec.TryParseForProtocol(wire[..end], 20231, 1793, out _), "Truncated login reply accepted at " + end);
        // The same descriptor under 1740 differs only in its wire ID.
        byte[] legacy = MagMessageCodec.SerializeForApplication(reply, 20231);
        Check(BinaryPrimitives.ReadUInt16BigEndian(legacy) == 0x002f && legacy.AsSpan(2).SequenceEqual(wire.AsSpan(2)), "1740 login reply body changed");
        // Fixed widths are enforced.
        reply.AccessKey = new byte[16];
        try { MagMessageCodec.SerializeForProtocol(reply, 20231, 1793); throw new Exception("Short access key accepted"); }
        catch (ArgumentException) { }
    }

    // The reply MAS issues for a login: what the client used to reach and bind MLS.
    public static void IssuedReply()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
        try { Issued(); }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }

    private static void Issued()
    {
        var registry = new MagLoginRegistry();
        var ticket = registry.IssueForAccount("synthetic212", 0x00000102, 1, DateTime.UtcNow);
        var response = ticket.CreateResponse(0x33);
        Check(response is MagRetailAccountLoginResponse, "Retail login reply type");
        byte[] wire = MagMessageCodec.SerializeForProtocol(response, 20231, 1793);
        Check(wire.Length == 159 && wire[0] == 0x00 && wire[1] == 0x31 && BinaryPrimitives.ReadUInt32BigEndian(wire.AsSpan(66)) == 0x33 &&
            BinaryPrimitives.ReadUInt32BigEndian(wire.AsSpan(74)) == 0x102 && wire[138] == 1, "Issued 1793 login reply fields");
        string Fixed(int offset) => Encoding.ASCII.GetString(wire, offset, 17).TrimEnd('\0');
        Check(Fixed(104) == ticket.AccessToken && Fixed(121) == ticket.SessionKey, "Issued access/session keys not at their offsets");
        Check(wire[120] == 0 && wire[137] == 0, "Access/session keys lost their NUL terminator");
    }

    // 0x0030 as the 2.12 client sends it: a 9-character name and an empty DNAS signature make 108 bytes.
    public static void RequestOffsets()
    {
        var request = new MagRetailAccountLoginRequest { TransactionId = 0x01020304, VersionMajor = 3, VersionMinor = 3, VersionBuild = 1,
            AccountName = "abcdefghi", CharacterEncoding = 0x11, Language = 0x22, DnasSignatureType = 0x33, DnasSignatureLength = 0x44, DnasSignature = "" };
        byte[] wire = MagMessageCodec.SerializeForProtocol(request, 20231, 1793);
        uint U32(int offset) => BinaryPrimitives.ReadUInt32BigEndian(wire.AsSpan(offset));
        Check(wire.Length == 108 && wire[0] == 0x00 && wire[1] == 0x30, "1793 login request shape changed: " + wire.Length);
        Check(U32(66) == 0x01020304 && U32(70) == 3 && U32(74) == 3 && U32(78) == 1, "Header/version offsets");
        Check(BinaryPrimitives.ReadUInt16BigEndian(wire.AsSpan(82)) == 9 && Encoding.ASCII.GetString(wire, 84, 9) == "abcdefghi", "Name offset");
        Check(U32(93) == 0x11 && U32(97) == 0x22 && U32(101) == 0x33 && wire[105] == 0x44 &&
            BinaryPrimitives.ReadUInt16BigEndian(wire.AsSpan(106)) == 0, "Trailer offsets");
        Check(MagMessageCodec.TryParseClientForProtocol(wire, 20231, 1793, out var parsed) && parsed is MagRetailAccountLoginRequest back &&
            back.AccountName == "abcdefghi" && back.VersionBuild == 1 && back.DnasSignature == "" && back.DnasSignatureLength == 0x44,
            "1793 login request did not round-trip");
    }
}
