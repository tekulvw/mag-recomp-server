using RT.Models.MAG;
using Server.Medius;

// Invented character values built in memory; no client data, captures or stores.
internal static class MlsRecordProtocolChecks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    private static MagCharacterRecord Record(uint id) => new MagCharacterRecord
    {
        AccountId = id, Name = "Synthetic" + id, Faction = 1, Level = 70, Experience = 111829, SkillPoints = 70,
        LeadershipLevel = 1, NpId = new byte[36],
        Loadouts = Enumerable.Range(0, 5).Select(_ => new MagLoadout()).ToArray(),
        Patch212Unknown16 = new ushort[] {0x0102, 0, 0, 0, 0, 0x0304},
        Patch212Unknown32 = new uint[] {0, 12345, 0, 0, 7}
    };

    private static MagMlsSession SessionUnder(uint protocol)
    {
        var settings = Server.Medius.Program.Settings;
        uint old = settings.MagProtocolVersion;
        try { settings.MagProtocolVersion = protocol; return new MagMlsSession(); }
        finally { settings.MagProtocolVersion = old; }
    }

    // The 1793 record (0x0267) is the v1.0 0x024F body, field for field, followed by six u16 and five u32
    // values: exactly 256 more bits. With those values zero, the 1793 bytes are the v1.0 body bytes and then
    // 32 zero bytes, whatever the body's bit length (its final padding bits are zero either way).
    public static void RecordTailIsV1BodyPlus256Bits()
    {
        foreach (var record in new[] {Record(42), new MagCharacterRecord(), Record(7)})
        {
            if (record.AccountId == 7) { record.Name = "Seven"; record.Level = 3; record.LeadershipLevel = 9; record.NpId[0] = 0x41; }
            record.Patch212Unknown16 = new ushort[6]; record.Patch212Unknown32 = new uint[5];
            var notification = new MagCharacterRecordNotification {Record = record};
            byte[] v1 = MagMessageCodec.SerializeForApplication(notification, 20231);
            byte[] v212 = MagMessageCodec.SerializeForProtocol(notification, 20231, 1793);
            Check(v1[0] == 0x02 && v1[1] == 0x4F && v212[0] == 0x02 && v212[1] == 0x67, "Record IDs changed");
            Check(v212.Length == v1.Length + 32, $"1793 record tail is {(v212.Length - v1.Length) * 8} bits, not 256");
            Check(v212.Skip(2).SequenceEqual(v1.Skip(2).Concat(new byte[32])), "1793 record body differs from the v1.0 body plus a zero tail");
        }
        // Nonzero tail values change only the bytes after the v1.0 body's last whole byte.
        var tailed = Record(42);
        var zero = Record(42); zero.Patch212Unknown16 = new ushort[6]; zero.Patch212Unknown32 = new uint[5];
        byte[] withTail = MagMessageCodec.SerializeForProtocol(new MagCharacterRecordNotification {Record = tailed}, 20231, 1793);
        byte[] withoutTail = MagMessageCodec.SerializeForProtocol(new MagCharacterRecordNotification {Record = zero}, 20231, 1793);
        byte[] body = MagMessageCodec.SerializeForApplication(new MagCharacterRecordNotification {Record = zero}, 20231);
        Check(withTail.Length == withoutTail.Length && withTail.Take(body.Length - 1).SequenceEqual(withoutTail.Take(body.Length - 1)) &&
            !withTail.SequenceEqual(withoutTail), "1793 tail values reached the v1.0 body");
    }

    // A reward commit publishes the record through each reservation's callback. Each recipient gets it in the
    // protocol its MLS session pinned at login: 0x0267 with the 1793 tail for 2.12, 0x024F for v1.0. The
    // server's setting at send time does not choose the encoding.
    public static void PushedRecordUsesSessionProtocol()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        try
        {
            settings.MagApplicationId = 20231;
            var v1 = SessionUnder(1740);
            var v212 = SessionUnder(1793);
            Check(v1.WireProtocolVersion == 1740 && v212.WireProtocolVersion == 1793, "Sessions did not pin their protocol");

            foreach (uint setting in new uint[] {1740, 1793})
            {
                settings.MagProtocolVersion = setting;
                var record = Record(42);
                var notification = new MagCharacterRecordNotification {Record = record};

                var wire212 = MagPluginRouting.ToMlsSession(notification, 20231, v212);
                Check(wire212.PluginId == MagPluginRouting.RetailMlsPluginId, $"setting {setting}: 2.12 record lost the MLS plugin id");
                Check(wire212.Payload[0] == 0x02 && wire212.Payload[1] == 0x67, $"setting {setting}: 2.12 record not sent as 0x0267");
                Check(wire212.Payload.SequenceEqual(MagMessageCodec.SerializeForProtocol(notification, 20231, 1793)),
                    $"setting {setting}: 2.12 record bytes differ from the 1793 codec");
                Check(MagMessageCodec.TryParseForProtocol(wire212.Payload, 20231, 1793, out var parsed212) &&
                    parsed212 is MagCharacterRecordNotification {Record: var r212} && r212.Level == 70 && r212.Experience == 111829 &&
                    r212.Patch212Unknown16.SequenceEqual(record.Patch212Unknown16) && r212.Patch212Unknown32.SequenceEqual(record.Patch212Unknown32),
                    $"setting {setting}: 2.12 record did not round-trip with its 1793 tail");

                // v1.0 is unchanged: the same bytes the protocol-less helper wrote under a v1.0 server.
                var wireV1 = MagPluginRouting.ToMlsSession(notification, 20231, v1);
                byte[] legacy = MagMessageCodec.SerializeForApplication(notification, 20231);
                Check(wireV1.PluginId == MagPluginRouting.RetailMlsPluginId && wireV1.Payload.SequenceEqual(legacy) &&
                    wireV1.Payload[0] == 0x02 && wireV1.Payload[1] == 0x4F, $"setting {setting}: v1.0 record bytes changed");
                Check(MagMessageCodec.TryParseForApplication(wireV1.Payload, 20231, out var parsedV1) &&
                    parsedV1 is MagCharacterRecordNotification {Record: var rV1} && rV1.Level == 70, $"setting {setting}: v1.0 record did not parse");
                Check(!wireV1.Payload.SequenceEqual(wire212.Payload), "v1.0 and 2.12 records encoded identically");
            }
            settings.MagProtocolVersion = 1740;
            Check(MagPluginRouting.ToMlsClient(new MagCharacterRecordNotification {Record = Record(42)}, 20231).Payload
                .SequenceEqual(MagPluginRouting.ToMlsSession(new MagCharacterRecordNotification {Record = Record(42)}, 20231, v1).Payload),
                "A v1.0 session's record differs from the v1.0 server default");

            // Party members each publish through their own session, so a mixed party gets mixed encodings.
            settings.MagProtocolVersion = 1793;
            var party = new[] {SessionUnder(1793), SessionUnder(1740), SessionUnder(1793), SessionUnder(1740)};
            for (int member = 0; member < party.Length; member++)
            {
                var payload = MagPluginRouting.ToMlsSession(new MagCharacterRecordNotification {Record = Record((uint)(100 + member))},
                    20231, party[member]).Payload;
                ushort type = (ushort)(payload[0] << 8 | payload[1]);
                bool is212 = party[member].WireProtocolVersion == 1793;
                Check(type == (is212 ? 0x0267 : 0x024F), $"party member {member}: record type 0x{type:X4}");
                Check(is212
                    ? MagMessageCodec.TryParseForProtocol(payload, 20231, 1793, out var m) && m is MagCharacterRecordNotification {Record.AccountId: var a} && a == 100 + member
                    : MagMessageCodec.TryParseForApplication(payload, 20231, out var l) && l is MagCharacterRecordNotification {Record.AccountId: var b} && b == 100 + member,
                    $"party member {member}: record did not parse in its own protocol");
            }

            bool threw = false;
            try { MagPluginRouting.ToMlsSession(new MagKeepAlive(), 20231, null); } catch (ArgumentNullException) { threw = true; }
            Check(threw, "A pushed message without a session guessed a protocol");
        }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }
}
